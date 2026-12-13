//! The surface audit — the consumption law's ratchet.
//!
//! An item in rut-ir is `pub` iff code outside `crates/rut-ir/src` names
//! it — by path, import, method call, enum variant, or doc-test example.
//! Everything else is `pub(crate)` or deleted. Nothing else enforces the
//! law (rustc has no dead-pub lint), so without this test the face can
//! only rot in one direction: it can only grow.
//!
//! The audit reads the workspace's external code text (crates +
//! examples, rut-ir's own integration tests included, rut-ir's src
//! excluded) plus rut-ir's own doc-test tokens — those compile against
//! the public face, so their identifiers count as external mentions —
//! and fails on:
//!
//! (a) any `pub` item whose name no external file even mentions;
//! (b) any `lib.rs` root re-export with no `rut_ir::X` rider.
//!
//! It is deliberately one-way: a common word in an unrelated file passes,
//! so it can only flag never-mentioned items — it never false-alarms, it
//! only ratchets. The scan is text-level, not semantic: visibility is
//! demoted or the item deleted by a human, this test only says who has
//! no consumer to point at.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

/// The workspace root — two levels above this crate's manifest dir.
fn workspace_root() -> PathBuf {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    root.canonicalize().expect("workspace root exists")
}

/// Directories never walked — build output, vendored trees, git.
const SKIP_DIRS: [&str; 5] = ["target", "node_modules", "book", "dist-book", ".git"];

/// Every `*.rs` file under `dir`, skipping `SKIP_DIRS` and `skip` (the
/// audited face itself — rut-ir's src is never its own consumer; its
/// tests ARE external consumers and stay in the walk).
fn walk_rs(dir: &Path, skip: Option<&Path>, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if skip == Some(path.as_path()) {
                continue;
            }
            let skipped = path
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| SKIP_DIRS.contains(&n));
            if skipped {
                continue;
            }
            walk_rs(&path, skip, out);
        } else if path.extension().and_then(|e| e.to_str()) == Some("rs") {
            out.push(path);
        }
    }
}

/// If a raw string literal starts at `i` — `r".."`, `r#".."#`, `br#".."#`
/// — the index just past its closing quote; `None` when the `r` is an
/// ordinary identifier char (`bar`) or opens a raw identifier (`r#type`).
/// The closing quote is hash-count-matched against the opening.
fn raw_string_end(b: &[u8], i: usize) -> Option<usize> {
    let n = b.len();
    if b[i] != b'r' || i + 1 >= n || (b[i + 1] != b'"' && b[i + 1] != b'#') {
        return None;
    }
    let ident = |c: u8| c == b'_' || c.is_ascii_alphanumeric();
    // the `r` must OPEN a literal — not end an identifier — except in
    // the `br` byte-string prefix
    let opens = i == 0 || !ident(b[i - 1]) || (b[i - 1] == b'b' && (i < 2 || !ident(b[i - 2])));
    if !opens {
        return None;
    }
    let mut hashes = 0usize;
    let mut j = i + 1;
    while j < n && b[j] == b'#' {
        hashes += 1;
        j += 1;
    }
    if j >= n || b[j] != b'"' {
        return None; // `r#ident`, not a literal
    }
    let mut k = j + 1;
    while k < n {
        if b[k] == b'"' {
            let mut m = k + 1;
            let mut found = 0usize;
            while m < n && b[m] == b'#' && found < hashes {
                found += 1;
                m += 1;
            }
            if found == hashes {
                return Some(m);
            }
        }
        k += 1;
    }
    Some(n) // unterminated — swallow the tail
}

/// If a char literal starts at `i` — `'x'`, `'\n'`, `'\u{10FFFF}'` — the
/// index past its closing quote; `None` for a lifetime (`'a`), which
/// passes through as code.
fn char_lit_end(b: &[u8], i: usize) -> Option<usize> {
    let n = b.len();
    if b[i] != b'\'' || i + 1 >= n {
        return None;
    }
    if b[i + 1] == b'\\' {
        // escape body — bounded (the longest, `\u{10FFFF}`, is 10 chars)
        // and single-line; anything longer is a lifetime
        let mut k = i + 2;
        while k < n && b[k] != b'\'' && b[k] != b'\n' && k - i <= 12 {
            k += 1;
        }
        if k < n && b[k] == b'\'' {
            return Some(k + 1);
        }
        None
    } else if i + 2 < n && b[i + 2] == b'\'' {
        Some(i + 3) // `'x'`
    } else {
        None // a lifetime
    }
}

/// Strip Rust's non-code from `src`: line comments, block comments
/// (nesting), string and byte-string literals (with `\` escapes), raw
/// strings (hash-count-matched), and char literals. Lifetimes pass
/// through. Stripped regions leave one space so a stripped literal never
/// fuses its neighboring identifiers into one token.
fn strip_non_code(src: &str) -> String {
    let b = src.as_bytes();
    let n = b.len();
    let mut out = String::with_capacity(src.len());
    let mut i = 0;
    while i < n {
        let c = b[i];
        if c == b'/' && i + 1 < n && b[i + 1] == b'/' {
            while i < n && b[i] != b'\n' {
                i += 1;
            }
        } else if c == b'/' && i + 1 < n && b[i + 1] == b'*' {
            i += 2;
            let mut depth = 1usize;
            while depth > 0 && i < n {
                if b[i] == b'/' && i + 1 < n && b[i + 1] == b'*' {
                    depth += 1;
                    i += 2;
                } else if b[i] == b'*' && i + 1 < n && b[i + 1] == b'/' {
                    depth -= 1;
                    i += 2;
                } else {
                    i += 1;
                }
            }
            out.push(' ');
        } else if c == b'"' {
            i += 1;
            while i < n {
                if b[i] == b'\\' {
                    i += 2;
                } else if b[i] == b'"' {
                    i += 1;
                    break;
                } else {
                    i += 1;
                }
            }
            out.push(' ');
        } else if let Some(end) = raw_string_end(b, i) {
            i = end;
            out.push(' ');
        } else if let Some(end) = char_lit_end(b, i) {
            i = end;
            out.push(' ');
        } else {
            out.push(c as char);
            i += 1;
        }
    }
    out
}

/// Every identifier in `text` ([A-Za-z_][A-Za-z0-9_]*), into `out`.
fn tokens(text: &str, out: &mut BTreeSet<String>) {
    let mut cur = String::new();
    for c in text.chars() {
        if c.is_ascii_alphanumeric() || c == '_' {
            cur.push(c);
        } else if !cur.is_empty() {
            out.insert(std::mem::take(&mut cur));
        }
    }
    if !cur.is_empty() {
        out.insert(cur);
    }
}

/// True when `s` is a plain identifier.
fn is_ident(s: &str) -> bool {
    let mut chars = s.chars();
    match chars.next() {
        Some(c) if c.is_ascii_alphabetic() || c == '_' => {}
        _ => return false,
    }
    chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Names reached through the crate root path over `text`: every
/// `rut_ir::X` capture, plus the entries of `rut_ir::{ .. }` brace groups
/// (each trimmed to its last `::` segment, any ` as Y` alias tail
/// stripped — the pre-alias name is the rider).
fn root_reachable(text: &str, out: &mut BTreeSet<String>) {
    for (idx, _) in text.match_indices("rut_ir::") {
        let rest = &text[idx + "rut_ir::".len()..];
        let mut chars = rest.chars();
        match chars.next() {
            Some('{') => {
                let group = match rest.find('}') {
                    Some(end) => &rest[..end],
                    None => rest,
                };
                for entry in group.split(',') {
                    let entry = entry.trim();
                    let entry = match entry.find(" as ") {
                        Some(p) => entry[..p].trim_end(),
                        None => entry,
                    };
                    let name = entry.rsplit("::").next().unwrap_or(entry).trim();
                    if is_ident(name) {
                        out.insert(name.to_string());
                    }
                }
            }
            Some(c) if c.is_ascii_alphabetic() || c == '_' => {
                let name: String = rest
                    .chars()
                    .take_while(|ch| ch.is_ascii_alphanumeric() || *ch == '_')
                    .collect();
                out.insert(name);
            }
            _ => {}
        }
    }
}

/// The declared name when `line` opens a `pub` item: `pub fn`/`struct`/
/// `enum`/`const`/`static`/`type`/`mod`/`trait`/`union`, with optional
/// `unsafe`/`const` riders. `pub use` and `pub(crate)`/`pub(super)` never
/// match — a qualifier or `use` sits where the required whitespace does.
fn pub_item(line: &str) -> Option<&str> {
    let rest = line.trim_start().strip_prefix("pub")?;
    if !rest.starts_with(char::is_whitespace) {
        return None;
    }
    let mut rest = rest.trim_start();
    if let Some(r) = rest.strip_prefix("unsafe") {
        if r.starts_with(char::is_whitespace) {
            rest = r.trim_start();
        }
    }
    // `const` is optional and backtracks: `pub const CONST: u8 = ..`
    // must still match (the keyword list carries `const` itself)
    if let Some(r) = rest.strip_prefix("const") {
        if r.starts_with(char::is_whitespace) {
            if let Some(name) = item_name(r.trim_start()) {
                return Some(name);
            }
        }
    }
    item_name(rest)
}

/// The name after the kind keyword in the remainder of a `pub` item line.
fn item_name(rest: &str) -> Option<&str> {
    const KINDS: [&str; 9] = [
        "fn", "struct", "enum", "const", "static", "type", "mod", "trait", "union",
    ];
    let (kind, tail) = rest.split_once(char::is_whitespace)?;
    if !KINDS.contains(&kind) {
        return None;
    }
    let name = tail.trim_start();
    let end = name
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .unwrap_or(name.len());
    let name = &name[..end];
    if name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_') {
        Some(name)
    } else {
        None
    }
}

/// The exported name of one `pub use` path piece — the alias after
/// ` as ` when aliased (the alias IS the root name), else the last
/// `::` segment.
fn export_name(path: &str) -> &str {
    let aliased = match path.find(" as ") {
        Some(p) => path[p + " as ".len()..].trim(),
        None => path,
    };
    aliased.rsplit("::").next().unwrap_or(aliased).trim()
}

/// The names one `lib.rs` `pub use` line re-exports at the root — the
/// entries of a `{ .. }` group, or the single path's exported name.
fn root_reexports(line: &str) -> Vec<&str> {
    let mut names = Vec::new();
    let rest = match line.trim_start().strip_prefix("pub use") {
        Some(r) if r.starts_with(char::is_whitespace) => r.trim_start(),
        _ => return names,
    };
    let path = rest.split(';').next().unwrap_or("").trim();
    match (path.find('{'), path.rfind('}')) {
        (Some(a), Some(b)) if a < b => {
            for entry in path[a + 1..b].split(',') {
                let entry = entry.trim();
                if !entry.is_empty() {
                    names.push(export_name(entry));
                }
            }
        }
        _ if !path.is_empty() => names.push(export_name(path)),
        _ => {}
    }
    names
}

/// The doc-test fence text in rut-ir's own sources: code between ```
/// fences on `///`/`//!`/`//` comment lines. Doc-tests compile against
/// the public face, so their identifiers count as external mentions.
fn collect_doctests(dir: &Path, out: &mut String) {
    let mut files = Vec::new();
    walk_rs(dir, None, &mut files);
    files.sort();
    for f in &files {
        let src = fs::read_to_string(f).unwrap_or_else(|e| panic!("read {}: {e}", f.display()));
        let mut fenced = false;
        for line in src.lines() {
            let t = line.trim_start();
            let body = t
                .strip_prefix("///")
                .or_else(|| t.strip_prefix("//!"))
                .or_else(|| t.strip_prefix("//"));
            let Some(body) = body else { continue };
            let body = body.strip_prefix(' ').unwrap_or(body);
            if body.contains("```") {
                fenced = !fenced;
                continue;
            }
            if fenced {
                out.push_str(body);
                out.push(' ');
            }
        }
    }
}

#[test]
fn surface_audit() {
    let root = workspace_root();
    let ir_src: PathBuf = root.join("crates").join("rut-ir").join("src");

    // the external code text: every workspace .rs beside rut-ir's src
    let mut files = Vec::new();
    walk_rs(&root.join("crates"), Some(ir_src.as_path()), &mut files);
    walk_rs(&root.join("examples"), Some(ir_src.as_path()), &mut files);
    files.sort();
    let mut external = String::new();
    for f in &files {
        let src = fs::read_to_string(f).unwrap_or_else(|e| panic!("read {}: {e}", f.display()));
        external.push_str(&strip_non_code(&src));
        external.push('\n');
    }

    // rut-ir's own doc-test tokens ride the external token set
    let mut doctests = String::new();
    collect_doctests(&ir_src, &mut doctests);

    let mut toks = BTreeSet::new();
    tokens(&external, &mut toks);
    tokens(&doctests, &mut toks);

    let mut reachable = BTreeSet::new();
    root_reachable(&external, &mut reachable);

    // (a) every pub item externally mentioned
    let mut ir_files = Vec::new();
    walk_rs(&ir_src, None, &mut ir_files);
    ir_files.sort();
    let mut drifted: Vec<String> = Vec::new();
    for f in &ir_files {
        let src = fs::read_to_string(f).unwrap_or_else(|e| panic!("read {}: {e}", f.display()));
        let rel = f.strip_prefix(&root).unwrap_or(f).display();
        for (idx, line) in src.lines().enumerate() {
            if let Some(name) = pub_item(line) {
                if !toks.contains(name) {
                    drifted.push(format!(
                        "{rel}:{}  {name}  — no external consumer names it \
                         (demote to pub(crate), delete it, or land its consumer \
                         in the same change)",
                        idx + 1
                    ));
                }
            }
        }
    }

    // (b) every root re-export carries a rut_ir::X rider
    let lib = fs::read_to_string(root.join("crates/rut-ir/src/lib.rs"))
        .unwrap_or_else(|e| panic!("read lib.rs: {e}"));
    for line in lib.lines() {
        for name in root_reexports(line) {
            if !reachable.contains(name) {
                drifted.push(format!(
                    "{name} — root re-export with no rut_ir::X rider (delete the re-export)"
                ));
            }
        }
    }

    assert!(
        drifted.is_empty(),
        "rut-ir's pub face drifted from the consumption law:\n{}",
        drifted.join("\n")
    );
}
