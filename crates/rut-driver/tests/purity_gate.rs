//! The wall law's mechanical gate: rut-driver's src is PURE — no fs,
//! no paths, no net, no env. The gate walks `src/**/*.rs` at test
//! time, strips `//` line comments, `/* */` block comments, and
//! `#[cfg(test)] mod … { … }` bodies (a crude brace-depth skipper —
//! `session/module.rs`'s one `std::fs::read` lives in a cfg(test)
//! block until it moves to tests/), then asserts the remaining text
//! spells none of the forbidden tokens. Crate doc prose stays
//! token-free by law, so the raw scan stays honest.

mod common;

use std::path::{Path, PathBuf};

/// The forbidden tokens: the two seams ([`Fs`](rut_driver::Fs),
/// [`Depot`](rut_driver::Depot)) are the only host contact the crate
/// may spell — std's fs/path/env namespaces and the wire's fetch
/// never appear in prod text.
const FORBIDDEN: [&str; 6] = [
    "std::fs",
    "std::path::",
    "PathBuf",
    "Path::",
    ".fetch(",
    "std::env::",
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

/// Strip line comments, block comments, and `#[cfg(test)] mod … { … }`
/// bodies — everything left is prod text.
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
        // a cfg(test) module: skip its whole body (brace-depth)
        if text[i..].starts_with("#[cfg(test)]") {
            let rest = &text[i + "#[cfg(test)]".len()..];
            if let Some(brace) = rest.find('{') {
                // only a module declaration follows the attribute —
                // other cfg(test) uses (allow lists) pass through
                let between = rest[..brace].trim();
                if between == "mod" || between.starts_with("mod ") {
                    let body_start = i + "#[cfg(test)]".len() + brace;
                    let Some(body_end) = matching_brace(text, body_start) else {
                        // unbalanced (a macro's odd braces) — keep the
                        // text; the crate has none today
                        out.push(text[i..].chars().next().unwrap());
                        i += 1;
                        continue;
                    };
                    i = body_end + 1;
                    out.push(' ');
                    continue;
                }
            }
        }
        let c = text[i..].chars().next().unwrap();
        out.push(c);
        i += c.len_utf8();
    }
    out
}

/// The index of the `}` matching the `{` at `open`.
fn matching_brace(text: &str, open: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut depth = 0usize;
    let mut i = open;
    let n = bytes.len();
    while i < n {
        match bytes[i] {
            b'"' => {
                // skip the string literal
                i += 1;
                while i < n {
                    if bytes[i] == b'\\' {
                        i += 2;
                        continue;
                    }
                    if bytes[i] == b'"' {
                        break;
                    }
                    i += 1;
                }
            }
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

#[test]
fn the_driver_wall_holds_no_host_tokens() {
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

/// The seam's sufficiency falsifier: the packer runs over a loader
/// that is not the real filesystem — the [`MemFs`] fake from
/// `depot_laws` (the crate's own test fake) answers the pack's reads,
/// proving the [`Packer`](rut_driver::Packer) needs nothing beyond the
/// two seams.
#[test]
fn the_packer_runs_over_a_fake_fs() {
    use rut_driver::{Depot, Fs, PackMode, Packer, Stat};

    /// The in-memory fake: a `BTreeMap` keyed by plain strings (the
    /// same shape `depot_laws` spells; duplicated here to keep the
    /// gate's deps zero) — read/list only, the packer's half.
    struct FakeFs(std::collections::BTreeMap<String, Vec<u8>>);

    impl FakeFs {
        fn write(&mut self, key: &str, bytes: &[u8]) {
            self.0.insert(key.to_string(), bytes.to_vec());
        }
    }

    impl Fs for FakeFs {
        fn read(&self, key: &str) -> Result<Vec<u8>, rut_driver::FsError> {
            self.0
                .get(key)
                .cloned()
                .ok_or_else(|| rut_driver::FsError::Other(format!("{key}: not found")))
        }

        fn list(&self, dir: &str) -> Result<Vec<Stat>, rut_driver::FsError> {
            let prefix = if dir.is_empty() || dir.ends_with('/') {
                dir.to_string()
            } else {
                format!("{dir}/")
            };
            let mut names: std::collections::BTreeMap<String, bool> = Default::default();
            for k in self.0.keys() {
                let Some(rest) = k.strip_prefix(&prefix) else {
                    continue;
                };
                if rest.is_empty() {
                    continue;
                }
                let seg = rest.split('/').next().unwrap().to_string();
                let deeper = rest.len() > seg.len();
                let is_dir = names.entry(seg).or_insert(false);
                if deeper {
                    *is_dir = true;
                }
            }
            Ok(names
                .into_iter()
                .map(|(name, is_dir)| Stat::new(name, is_dir))
                .collect())
        }

        fn write(&mut self, _key: &str, _bytes: &[u8]) -> Result<(), rut_driver::FsError> {
            Err(rut_driver::FsError::Other("the fake is read-only".into()))
        }

        fn rename(&mut self, _from: &str, _to: &str) -> Result<(), rut_driver::FsError> {
            Err(rut_driver::FsError::Other("the fake is read-only".into()))
        }

        fn remove_file(&mut self, _key: &str) -> Result<(), rut_driver::FsError> {
            Err(rut_driver::FsError::Other("the fake is read-only".into()))
        }

        fn remove_dir(&mut self, _key: &str) -> Result<(), rut_driver::FsError> {
            Err(rut_driver::FsError::Other("the fake is read-only".into()))
        }
    }

    // a flat one-package project, packed over the fake — the pack
    // walks, compiles, and emits with NO filesystem behind it
    let mut fake = FakeFs(Default::default());
    fake.write("app/rut.jsonc", br#"{"name": "app"}"#);
    fake.write(
        "app/src/mod.rut",
        b"pub fn four() -> i64 { return 4; }\nentry fn main() -> i64 { return four(); }\n",
    );
    let depot = rut_native::MemDepot::new();
    let packed = Packer::builder(&fake, &depot)
        .mode(PackMode::Bin)
        .build()
        .pack("app")
        .expect("the packer runs over the fake");
    let program = rut_driver::Bundle::parse(packed.bytes()).expect("the artifact parses");
    let compiled = rut_driver::Session::builder()
        .bundle(program)
        .build()
        .compile()
        .expect("the packed program compiles");
    assert!(
        compiled.graph.diags.is_empty(),
        "{:?}",
        compiled.graph.diags
    );
    let _ = Depot::entry(&depot, "app", "", "");
}
