//! The stage-capsule gate: the compiler's stage types keep their state
//! private and nothing under `src` is write-only. Walks every `.rs`
//! under this crate's `src`, strips comments and blanks string-literal
//! content (the same scanner stance as `spec_gate.rs` — the gates
//! carry their own copy), and fails naming file + line when:
//!
//! - any source file spells `allow(dead_code)` (nothing is dead, and
//!   no lint silence hides it — the stage-capsule law);
//! - a named capsule (`GraphWalk`, `Instantiate`, `AsyncMint`,
//!   `UnitCompiler`, `UseIndex`) gives a field a visibility qualifier —
//!   a capsule's state is private to its own file; a question gets a
//!   door, never a field.

use std::path::{Path, PathBuf};

/// the capsules whose fields must stay private: (file under `src/`,
/// the type's name)
const CAPSULES: [(&str, &str); 5] = [
    ("graph/walk.rs", "GraphWalk"),
    ("graph/instantiate.rs", "Instantiate"),
    ("lir/asyncfn.rs", "AsyncMint"),
    ("compile/mod.rs", "UnitCompiler"),
    ("check/uses.rs", "UseIndex"),
];

/// Every `.rs` file under `crates/rut-compiler/src`.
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
    assert!(
        out.len() > 20,
        "the walk found the crate's sources: {}",
        out.len()
    );
    out
}

/// Strip `//` line comments and nested `/* */` block comments; newlines
/// inside block comments are kept so line numbers stay accurate.
fn strip_comments(text: &str) -> String {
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
                    if bytes[i] == b'\n' {
                        out.push('\n');
                    }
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

/// Blank out string-literal content (newlines kept) so a forbidden word
/// inside a diagnostic string is not mistaken for an identifier.
fn mask_strings(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'"' {
            out.push('"');
            i += 1;
            while i < bytes.len() {
                if bytes[i] == b'\\' {
                    out.push(' ');
                    i += 1;
                    if i < bytes.len() {
                        out.push(if bytes[i] == b'\n' { '\n' } else { ' ' });
                        i += 1;
                    }
                    continue;
                }
                if bytes[i] == b'"' {
                    out.push('"');
                    i += 1;
                    break;
                }
                let c = text[i..].chars().next().unwrap();
                out.push(if c == '\n' { '\n' } else { ' ' });
                i += c.len_utf8();
            }
            continue;
        }
        let c = text[i..].chars().next().unwrap();
        out.push(c);
        i += c.len_utf8();
    }
    out
}

/// Comments stripped and string contents blanked: pure code text.
fn code_only(text: &str) -> String {
    mask_strings(&strip_comments(text))
}

fn is_ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

fn line_of(text: &str, offset: usize) -> usize {
    text[..offset].matches('\n').count() + 1
}

/// Every identifier token with its byte range.
fn words(text: &str) -> Vec<(&str, usize, usize)> {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if is_ident_byte(bytes[i]) {
            let start = i;
            while i < bytes.len() && is_ident_byte(bytes[i]) {
                i += 1;
            }
            out.push((&text[start..i], start, i));
        } else {
            i += 1;
        }
    }
    out
}

#[test]
fn nothing_under_src_carries_a_dead_code_allow() {
    let mut hits = Vec::new();
    for file in src_files() {
        let text = std::fs::read_to_string(&file).expect("read src file");
        let code = code_only(&text);
        for (word, start, end) in words(&code) {
            if word != "allow" {
                continue;
            }
            // the identifier sequence `allow` `(` `dead_code`, however
            // its arguments are spaced
            let mut i = end;
            while i < code.len() && bytes_are_space(&code, i) {
                i += 1;
            }
            if i >= code.len() || !code[i..].starts_with('(') {
                continue;
            }
            i += 1;
            while i < code.len() && bytes_are_space(&code, i) {
                i += 1;
            }
            if code[i..].starts_with("dead_code") {
                let after = i + "dead_code".len();
                if after >= code.len() || !is_ident_byte(code.as_bytes()[after]) {
                    hits.push(format!(
                        "{}:{}: `allow(dead_code)`",
                        file.display(),
                        line_of(&code, start)
                    ));
                }
            }
        }
    }
    assert!(
        hits.is_empty(),
        "nothing under src is write-only or constant — no `allow(dead_code)` may hide it:\n{}",
        hits.join("\n")
    );
}

/// One ASCII space byte (a char-boundary-safe whitespace skip).
fn bytes_are_space(code: &str, i: usize) -> bool {
    let b = code.as_bytes()[i];
    b == b' ' || b == b'\t' || b == b'\n' || b == b'\r'
}

/// A `struct <name>` definition's body — the open-brace byte offset
/// (for line math) and the slice `{..}` to its matching brace — or
/// `None` when the name defines no struct in the code text.
fn struct_body<'a>(code: &'a str, name: &str) -> Option<(usize, &'a str)> {
    let bytes = code.as_bytes();
    for (word, _, end) in words(code) {
        if word != "struct" {
            continue;
        }
        // the definition's own identifier must be the capsule's name
        let mut i = end;
        while i < bytes.len() && bytes_are_space(code, i) {
            i += 1;
        }
        if !code[i..].starts_with(name) {
            continue;
        }
        let after = i + name.len();
        if after < bytes.len() && is_ident_byte(bytes[after]) {
            continue; // a longer name (`GraphWalkOther`) — not this one
        }
        // the body: the first `{` after the name (the generic list
        // holds no braces), to its matching brace
        let open = code[after..].find('{')? + after;
        let mut depth = 1usize;
        let mut close = open + 1;
        while close < bytes.len() {
            match bytes[close] {
                b'{' => depth += 1,
                b'}' => {
                    depth -= 1;
                    if depth == 0 {
                        return Some((open, &code[open..=close]));
                    }
                }
                _ => {}
            }
            close += 1;
        }
        return Some((open, &code[open..])); // unbalanced — the walk reads it
    }
    None
}

#[test]
fn the_named_capsules_expose_no_field() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut failures = Vec::new();
    for (file, name) in CAPSULES {
        let path = src.join(file);
        let text = std::fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
        let code = code_only(&text);
        let Some((open, body)) = struct_body(&code, name) else {
            failures.push(format!(
                "{}: no `struct {name}` definition — the capsule moved or died",
                path.display()
            ));
            continue;
        };
        let first_line = line_of(&code, open);
        for (n, line) in body.lines().enumerate() {
            if line.trim_start().starts_with("pub") {
                failures.push(format!(
                    "{}:{}: `{name}`'s state must be private — `{}`",
                    path.display(),
                    first_line + n,
                    line.trim_start()
                ));
            }
        }
    }
    assert!(
        failures.is_empty(),
        "a capsule's state is private to its own file; a question gets a door:\n{}",
        failures.join("\n")
    );
}
