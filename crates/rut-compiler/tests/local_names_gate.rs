//! The package-name-table gate: the table lives on the package, a
//! compile copies it, the crossing re-mints once, and no bare crossing
//! id survives under `keyed/` or `typed/` (N1, N2, N5, N8).

use std::path::{Path, PathBuf};

fn src_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("src")
}

fn src_files() -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![src_root()];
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

fn rel(path: &Path) -> String {
    path.strip_prefix(src_root())
        .expect("under src/")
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

/// Blank out string-literal content (newlines kept) so a token inside a
/// diagnostic string is not mistaken for code.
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

fn code_only(text: &str) -> String {
    mask_strings(&strip_comments(text))
}

fn code_of(rel_path: &str) -> String {
    code_only(&std::fs::read_to_string(src_root().join(rel_path)).expect("read source"))
}

/// A `struct <name>` body slice `{..}` in code text.
fn struct_body<'a>(code: &'a str, name: &str) -> &'a str {
    let key = format!("struct {name} ");
    let at = code
        .find(&key)
        .unwrap_or_else(|| panic!("no `struct {name}` definition"));
    let open = at + code[at..].find('{').expect("a struct body");
    let bytes = code.as_bytes();
    let mut depth = 1usize;
    let mut i = open + 1;
    while i < bytes.len() {
        match bytes[i] {
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    return &code[open..=i];
                }
            }
            _ => {}
        }
        i += 1;
    }
    panic!("unbalanced `struct {name}` body");
}

fn fields_of(body: &str) -> Vec<String> {
    let mut fields = Vec::new();
    for line in body.lines() {
        let line = line.trim();
        let line = line.strip_prefix("pub(crate)").unwrap_or(line).trim();
        let line = line.strip_prefix("pub").unwrap_or(line).trim();
        let Some((name, _)) = line.split_once(':') else {
            continue;
        };
        let name = name.trim();
        if !name.is_empty() && name.bytes().all(|b| b.is_ascii_lowercase() || b == b'_') {
            fields.push(name.to_string());
        }
    }
    fields
}

#[test]
fn the_compiler_carries_no_package_builder_state() {
    let code = code_of("session/mod.rs");
    assert!(
        code.contains("pub struct Compiler;"),
        "the compiler is a stateless entry over the package model slice"
    );
    assert!(
        !code.contains("staged: Vec"),
        "the compiler keeps no staged-package builder storage"
    );
    assert!(
        !code.contains("names: Interner"),
        "the compiler carries no name table"
    );
}

#[test]
fn the_package_owns_its_name_table() {
    let code = code_of("session/load.rs");
    let body = struct_body(&code, "Pkg<'a>");
    assert_eq!(
        fields_of(body),
        vec![
            "spec",
            "files",
            "modules",
            "deps",
            "dev_deps",
            "capabilities",
            "engine_builtin",
            "names"
        ]
    );
    assert!(
        code.contains("fn load<P: PackageInput>(pkg: &'a P) -> Pkg<'a>"),
        "Pkg::load borrows the package model's parsed docs and name table"
    );
}

#[test]
fn the_table_has_two_constructors_and_one_crossing() {
    let mut new_sites: Vec<String> = Vec::new();
    let mut clones: Vec<String> = Vec::new();
    let mut crossings: Vec<String> = Vec::new();
    let mut resolver_calls: Vec<String> = Vec::new();
    for path in src_files() {
        let file = rel(&path);
        let code = code_only(&std::fs::read_to_string(&path).expect("read source"));
        let new_count = code.matches("Interner::new(").count();
        for _ in 0..new_count {
            new_sites.push(file.clone());
        }
        let clone_count = code.matches("pkg.names.clone()").count();
        for _ in 0..clone_count {
            clones.push(file.clone());
        }
        let cross_count = code.matches("reached.in_names(").count();
        for _ in 0..cross_count {
            crossings.push(file.clone());
        }
        for line in code.lines() {
            if line.contains("ImportResolver::resolve(") && !line.contains("fn resolve(") {
                resolver_calls.extend(std::iter::repeat_n(
                    file.clone(),
                    line.matches("ImportResolver::resolve(").count(),
                ));
            }
        }
    }
    new_sites.sort();
    assert!(
        new_sites.is_empty(),
        "the compiler mints no `Interner::new(` — the package model owns the table: {new_sites:?}"
    );
    assert_eq!(
        clones,
        vec!["pkg/pipeline.rs".to_string()],
        "`pkg.names.clone()` appears exactly once, at the compile's first act"
    );
    assert_eq!(
        crossings,
        vec!["pkg/pipeline.rs".to_string()],
        "`reached.in_names(` appears exactly once, at the crossing"
    );
    assert_eq!(
        resolver_calls,
        vec!["pkg/pipeline.rs".to_string()],
        "`ImportResolver::resolve(` is called exactly once, by `Compile::compile`"
    );
    let walk = code_of("graph/walk.rs");
    assert!(
        !walk.contains("ImportResolver::resolve("),
        "the graph walk never resolves a package's imports"
    );
}

#[test]
fn the_uncrossed_signatures_spell_no_table() {
    for (file, needle) in [
        ("graph/walk.rs", "pub(crate) fn compile("),
        ("graph/walk.rs", "fn run(mut self"),
        ("pkg/pipeline.rs", "pub(crate) fn compile<'a>("),
        (
            "session/mod.rs",
            "fn load<P: PackageInput>(&mut self, source",
        ),
    ] {
        let code = code_of(file);
        let start = code
            .find(needle)
            .unwrap_or_else(|| panic!("{file}: missing `{needle}`"));
        let tail = &code[start..];
        let end = tail
            .find('{')
            .or_else(|| tail.find(';'))
            .unwrap_or(tail.len());
        let signature = &tail[..end];
        assert!(
            !signature.contains("Interner"),
            "{file}: `{needle}` carries no table: {signature}"
        );
    }
}

#[test]
fn no_bare_crossing_id_survives() {
    let mut hits = Vec::new();
    for file in ["keyed/key.rs", "keyed/data.rs", "typed/ir.rs"] {
        let code = code_of(file);
        for (i, line) in code.lines().enumerate() {
            let bare = [
                ": IdentId",
                ": rut_ast::IdentId",
                "(IdentId)",
                "(rut_ast::IdentId)",
            ]
            .iter()
            .any(|token| line.contains(token));
            if bare {
                assert!(
                    file == "keyed/key.rs"
                        && (line.contains("symbol: IdentId")
                            || line.contains("symbol: rut_ast::IdentId")),
                    "{file}:{}: a bare crossing id: {line}",
                    i + 1
                );
                hits.push((file, i + 1));
            }
        }
    }
    assert_eq!(hits.len(), 1, "hits: {hits:?}");
    assert_eq!(
        hits[0].0, "keyed/key.rs",
        "only BuiltinOp.symbol's bare id survives the crossing vocabulary"
    );
}
