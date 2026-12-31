//! The wall law's mechanical gate: rut-driver's src is PURE — no fs,
//! no paths, no net, no env. The gate walks `src/**/*.rs` at test
//! time, strips `//` line comments and `/* */` block comments, then
//! asserts the remaining text spells none of the forbidden tokens.
//! (Since Phase 8 the crate's src carries NO `#[cfg(test)]` module —
//! Phases 5 and 8 moved or rewrote them all — so the old cfg(test)
//! region skipper is gone: the raw scan is the whole gate.) Crate doc
//! prose stays token-free by law, so the raw scan stays honest.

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

/// Strip line comments and block comments — everything left is prod
/// text (the crate's src carries no `#[cfg(test)]` module to skip).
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
/// that is not the real filesystem — the shared [`MemFs`] fake (the
/// Phase 1 fake, `common/memfs`, the same instance `depot_laws`
/// spells) answers the pack's reads, proving the
/// [`Packer`](rut_driver::Packer) needs nothing beyond the two seams.
#[test]
fn the_packer_runs_over_a_fake_fs() {
    use common::memfs::MemFs;
    use rut_driver::{Fs, Key, Packer};

    // a flat one-package project, packed over the fake — the pack
    // walks, stages, and emits with NO filesystem behind it
    let mut fake = MemFs::new();
    let root = Key::root().resolve("app");
    fake.write(&root.resolve("rut.jsonc"), br#"{"name": "app"}"#)
        .expect("the fake writes");
    fake.write(
        &root.resolve("src/index.rut"),
        b"export function four() -> int64 { return 4; }\noffer function main() -> int64 { return four(); }\n",
    )
    .expect("the fake writes");
    let depot = rut_native::MemDepot::new();
    let packed = Packer::builder(&fake, &depot)
        .build()
        .pack(&root)
        .expect("the packer runs over the fake");
    let program = rut_driver::Bundle::parse(packed.bytes()).expect("the artifact parses");
    let compiled = rut_driver::Session::builder()
        .bundle(program)
        .build()
        .compile()
        .expect("the packed program compiles");
    assert!(
        common::GraphOutput::from_compiled(compiled.clone())
            .diags
            .is_empty(),
        "{:?}",
        common::GraphOutput::from_compiled(compiled.clone()).diags
    );
}
