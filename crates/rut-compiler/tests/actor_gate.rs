//! The stage-actor gate: every stage verb lives on the actor that owns the
//! state it drives (the stage-actor law). Walks this crate's `src` (the
//! same scanner stance as `capsule_gate.rs` — the gates carry their own
//! copy) and fails naming file + line when:
//!
//! - a retired spelling of the pre-actor shapes is still present
//!   (`WalkData`, `PlaceCtx`, `compile_pkgs`, `AskCtx`, `TypeAsker`,
//!   `RunOut`, `SnapshotInputs`, `MintRows`);
//! - a `fn` carries two or more of the compile's tables as parameters
//!   (`CompileInputs`, `PkgScope`, `Types`, `Build`, `HostRows`);
//! - a `&Compile` / `&mut Compile` parameter appears outside the six
//!   actor-door rows on another type (`ACTOR_BORROWS`);
//! - `struct Compile` carries a borrowed table;
//! - the name world is written outside its two writers (`bind.rs` and
//!   `declare/**`).

use std::path::{Path, PathBuf};

/// The six doors on another type that store or drive the actor.
const ACTOR_BORROWS: [(&str, &str); 6] = [
    ("pkg/body/mod.rs", "new"),
    ("pkg/body/compile.rs", "compile"),
    ("pkg/body/compile.rs", "field_init_ir"),
    ("pkg/body/tyenv.rs", "new"),
    ("pkg/lower/mod.rs", "new"),
    ("pkg/lower/place.rs", "record"),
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

fn rel(path: &Path) -> String {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    path.strip_prefix(&root)
        .expect("file under src")
        .to_string_lossy()
        .replace('\\', "/")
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

/// One ASCII space byte (a char-boundary-safe whitespace skip).
fn bytes_are_space(code: &str, i: usize) -> bool {
    let b = code.as_bytes()[i];
    b == b' ' || b == b'\t' || b == b'\n' || b == b'\r'
}

/// A `struct <name>` definition's body — the open-brace byte offset
/// (for line math) and the slice `{..}` to its matching brace.
fn struct_body<'a>(code: &'a str, name: &str) -> Option<(usize, &'a str)> {
    let bytes = code.as_bytes();
    for (word, _, end) in words(code) {
        if word != "struct" {
            continue;
        }
        let mut i = end;
        while i < bytes.len() && bytes_are_space(code, i) {
            i += 1;
        }
        if !code[i..].starts_with(name) {
            continue;
        }
        let after = i + name.len();
        if after < bytes.len() && is_ident_byte(bytes[after]) {
            continue;
        }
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
        return Some((open, &code[open..]));
    }
    None
}

/// Every `fn` definition's name, parameter-list text and line.
fn fn_params(code: &str) -> Vec<(&str, &str, usize)> {
    let mut out = Vec::new();
    for (word, start, end) in words(code) {
        if word != "fn" {
            continue;
        }
        let bytes = code.as_bytes();
        let mut i = end;
        while i < bytes.len() && bytes_are_space(code, i) {
            i += 1;
        }
        let name_start = i;
        while i < bytes.len() && is_ident_byte(bytes[i]) {
            i += 1;
        }
        if i == name_start {
            continue;
        }
        let name = &code[name_start..i];
        // skip the generic parameter list up to the signature's `(`
        while i < bytes.len() && code.as_bytes()[i] != b'(' {
            if code.as_bytes()[i] == b'{' || code.as_bytes()[i] == b';' {
                break;
            }
            i += 1;
        }
        if i >= bytes.len() || code.as_bytes()[i] != b'(' {
            continue;
        }
        let open = i;
        let mut depth = 0usize;
        let mut close = i;
        while close < bytes.len() {
            match code.as_bytes()[close] {
                b'(' => depth += 1,
                b')' => {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                }
                _ => {}
            }
            close += 1;
        }
        if close >= bytes.len() {
            continue;
        }
        out.push((name, &code[open + 1..close], line_of(code, start)));
    }
    out
}

#[test]
fn the_retired_spellings_are_gone() {
    const RETIRED: [&str; 9] = [
        "WalkData",
        "PlaceCtx",
        "compile_pkgs",
        "AskCtx",
        "TypeAsker",
        "dyn TypeAsker",
        "RunOut",
        "SnapshotInputs",
        "MintRows",
    ];
    let mut hits = Vec::new();
    for file in src_files() {
        let text = std::fs::read_to_string(&file).expect("read src file");
        for retired in RETIRED {
            if text.contains(retired) {
                hits.push(format!("{}: the retired `{retired}`", file.display()));
            }
        }
    }
    assert!(
        hits.is_empty(),
        "the stage-actor law retires the old shapes outright:\n{}",
        hits.join("\n")
    );
}

#[test]
fn no_fn_takes_two_compile_tables() {
    const TABLES: [&str; 5] = ["CompileInputs", "PkgScope", "Types", "Build", "HostRows"];
    let mut hits = Vec::new();
    for file in src_files() {
        let text = std::fs::read_to_string(&file).expect("read src file");
        let code = code_only(&text);
        for (name, params, line) in fn_params(&code) {
            let mut found: Vec<&str> = Vec::new();
            for (w, _, _) in words(params) {
                if TABLES.contains(&w) && !found.contains(&w) {
                    found.push(w);
                }
            }
            if found.len() >= 2 {
                hits.push(format!(
                    "{}:{line}: `{name}` takes {}",
                    file.display(),
                    found.join(", ")
                ));
            }
        }
    }
    assert!(
        hits.is_empty(),
        "a stage takes `self`, never a bundle of the compile's tables:\n{}",
        hits.join("\n")
    );
}

#[test]
fn actor_borrows_are_exactly_the_gate_list() {
    let mut actual: Vec<(String, String, usize)> = Vec::new();
    let mut hits = Vec::new();
    for file in src_files() {
        let text = std::fs::read_to_string(&file).expect("read src file");
        let code = code_only(&text);
        let rf = rel(&file);
        for (name, params, line) in fn_params(&code) {
            let mut actor_param = false;
            let ws = words(params);
            let mut i = 0;
            while i < ws.len() {
                if ws[i].0 == "Compile" {
                    // preceding words: `mut`, optional lifetime, and `&`
                    let before = &params[..ws[i].1];
                    let trimmed = before.trim_end();
                    let mut rest = trimmed.strip_suffix("mut").unwrap_or(trimmed).trim_end();
                    // a lifetime token `'a` is not a `word` (the `'` is
                    // separate), so trim it off if present
                    if let Some(sp) = rest.rfind('\'') {
                        let life = &rest[sp + 1..];
                        if !life.is_empty()
                            && life.bytes().all(is_ident_byte)
                            && !life.bytes().all(|b| b.is_ascii_digit())
                        {
                            rest = rest[..sp].trim_end();
                        }
                    }
                    if rest.ends_with('&') {
                        actor_param = true;
                    }
                }
                i += 1;
            }
            if actor_param {
                actual.push((rf.clone(), name.to_string(), line));
            }
        }
        // the name-world writers: no mutating scope door outside them
        let writer = rf == "pkg/bind.rs" || rf.starts_with("pkg/declare/");
        if !writer {
            const DOORS: [&str; 12] = [
                "record_",
                "add_builtin_impl",
                "claim_",
                "collect",
                "declare_",
                "resolve_template_fields",
                "resolve_data_fields",
                "resolve_iface_sigs",
                "check_offers",
                "compile_module_consts",
                "validate_",
                "gate_intrinsic_pkg",
            ];
            let mut at = 0;
            while let Some(found) = code[at..].find(".scope.") {
                let s = at + found + ".scope.".len();
                let rest = &code[s..];
                if let Some(door) = DOORS.iter().find(|d| rest.starts_with(**d)) {
                    hits.push(format!(
                        "{}:{}: `.scope.{door}` outside the name-world writers",
                        file.display(),
                        line_of(&code, s)
                    ));
                }
                at = s;
            }
            for banned in [
                "&mut self.scope",
                "&mut *self.scope",
                "&mut self.compile.scope",
                "&mut *self.compile.scope",
            ] {
                if code.contains(banned) {
                    hits.push(format!(
                        "{}: `{banned}` outside the name-world writers",
                        file.display()
                    ));
                }
            }
        }
    }
    for (f, n, line) in &actual {
        if !ACTOR_BORROWS.contains(&(f.as_str(), n.as_str())) {
            hits.push(format!(
                "{f}:{line}: `{n}` takes `&Compile` / `&mut Compile`"
            ));
        }
    }
    for (f, n) in ACTOR_BORROWS {
        if !actual.iter().any(|(af, an, _)| af == f && an == n) {
            hits.push(format!("ACTOR_BORROWS row `({f}, {n})` is stale"));
        }
    }
    assert!(
        hits.is_empty(),
        "the actor is reached through `self`; only the listed doors on another type take it:\n{}",
        hits.join("\n")
    );
}

#[test]
fn compile_owns_its_tables() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/pkg/mod.rs");
    let text = std::fs::read_to_string(&path).expect("read pkg/mod.rs");
    let code = code_only(&text);
    let Some((open, body)) = struct_body(&code, "Compile") else {
        panic!("pkg/mod.rs: no `struct Compile` definition — the actor moved or died");
    };
    let line = line_of(&code, open);
    assert!(
        !body.contains("&'a mut"),
        "{}:{line}: `Compile` must own its tables, not borrow them mutably",
        path.display()
    );
}
