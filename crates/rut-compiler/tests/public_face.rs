//! The compiler class-face law's mechanical gate: `rut-compiler` has ONE
//! public face at crate root — named capability classes plus the data
//! records they speak — and every module stays private. The gate walks
//! `src/` at test time, strips comments (the same scanner stance as
//! `test_home_gate.rs`), and asserts: `src/lib.rs` declares no `pub mod`;
//! the internal implementation files declare no bare `pub` item or field
//! (only `pub(crate)`/`pub(super)`/private); the retired
//! `compile_program_pre` helper is gone; the root `pub use`
//! identifier set equals the contract exactly; and no declared type
//! abbreviates `Module` as `Mod`.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// The exact root `pub use` identifier set of the compiler class face.
const EXPECTED_ROOT_PUB_USE: [&str; 45] = [
    "Compilation",
    "DoubledSpelling",
    "BadSpec",
    "EmitError",
    "Emitted",
    "HostBindingId",
    "HostDemandRow",
    "HostProviders",
    "OfferSig",
    "PackageDiag",
    "ProviderDecl",
    "ProviderKind",
    "Spec",
    "identity",
    "is_identity",
    "parse_identity",
    "DEPS_DIR",
    "url_origin",
    "valid_pkg_name",
    "valid_registry_origin",
    "valid_version",
    "valid_version_request",
    "version_satisfies",
    "Builtin",
    "Manifest",
    "ManifestError",
    "MidMiss",
    "ModuleSource",
    "ModuleEdges",
    "ModuleId",
    "ModuleTree",
    "ModuleTreeBuilder",
    "ReexportEdge",
    "ReexportTarget",
    "SpecEdge",
    "SpecLookup",
    "SpecRefused",
    "Compiler",
    "HostBindings",
    "HostKey",
    "HostRow",
    "LoadedPackages",
    "StagedPkg",
    "host_rows",
    "refusal_msg",
];

fn src_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("src")
}

fn collect_rs(dir: &Path, out: &mut Vec<PathBuf>) {
    assert!(dir.is_dir(), "directory exists: {}", dir.display());
    for entry in std::fs::read_dir(dir).expect("read src dir") {
        let entry = entry.expect("src dir entry");
        let path = entry.path();
        if path.is_dir() {
            collect_rs(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

/// All `.rs` files under the crate's `src/`.
fn src_files() -> Vec<PathBuf> {
    let mut out = Vec::new();
    collect_rs(&src_root(), &mut out);
    out.sort();
    assert!(
        out.len() > 20,
        "the walk found the crate's modules: {}",
        out.len()
    );
    out
}

/// The internal implementation files that must carry no bare `pub`
/// declaration: the package's directories plus the listed leaf files.
fn internal_files() -> Vec<PathBuf> {
    let src = src_root();
    let mut files = Vec::new();
    for dir in [
        "pkg/state",
        "pkg/declare",
        "pkg/resolve",
        "pkg/body",
        "pkg/lower",
        "typed",
    ] {
        collect_rs(&src.join(dir), &mut files);
    }
    for rel in [
        "graph/walk.rs",
        "graph/program.rs",
        "keyed/data.rs",
        "keyed/key.rs",
        "keyed/label.rs",
        "keyed/native.rs",
        "link/mod.rs",
        "link/label.rs",
        "pkg/data.rs",
        "pkg/label.rs",
        "pkg/typecheck.rs",
        "pkg/templates.rs",
        "pkg/pipeline.rs",
        "pkg/imports.rs",
        "pkg/inputs.rs",
        "pkg/bind.rs",
        "pkg/roots.rs",
        "pkg/scope.rs",
        "pkg/exports.rs",
        "pkg/bodies.rs",
        "pkg/mono.rs",
        "host.rs",
        "session/error.rs",
        "wasm/captures.rs",
        "wasm/ctx.rs",
        "wasm/emit.rs",
        "wasm/lower.rs",
        "wasm/plan.rs",
    ] {
        let path = src.join(rel);
        assert!(path.is_file(), "internal file exists: {}", path.display());
        files.push(path);
    }
    files.sort();
    files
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

/// Blank out string-literal content (newlines kept) so a `pub` or `use`
/// word inside a diagnostic string is not mistaken for a declaration.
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

/// Bare `pub` declarations in code text (restricted `pub(crate)` and
/// `pub(super)` are allowed).
fn bare_pub_hits(text: &str) -> Vec<(usize, String)> {
    let bytes = text.as_bytes();
    let mut hits = Vec::new();
    for (word, start, end) in words(text) {
        if word != "pub" {
            continue;
        }
        let mut j = end;
        while j < bytes.len() && bytes[j].is_ascii_whitespace() {
            j += 1;
        }
        if j < bytes.len() && bytes[j] == b'(' {
            let Some(close) = text[j..].find(')') else {
                hits.push((start, "unterminated `pub(` visibility".to_string()));
                continue;
            };
            let inner = text[j + 1..j + close].trim();
            if inner != "crate" && inner != "super" {
                hits.push((
                    start,
                    format!("unsupported visibility `pub({inner})` (only `pub(crate)`/`pub(super)`/private)"),
                ));
            }
        } else {
            let snippet: String = text[start..text.len().min(start + 40)]
                .lines()
                .next()
                .unwrap_or("")
                .to_string();
            hits.push((start, format!("bare `pub` declaration: `{snippet}`")));
        }
    }
    hits
}

fn split_top_level_commas(s: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut depth = 0usize;
    let mut start = 0;
    for (i, c) in s.char_indices() {
        match c {
            '{' => depth += 1,
            '}' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => {
                out.push(&s[start..i]);
                start = i + c.len_utf8();
            }
            _ => {}
        }
    }
    out.push(&s[start..]);
    out
}

fn collect_use_leaves(tree: &str, out: &mut BTreeSet<String>) {
    let tree = tree.trim();
    if tree.is_empty() {
        return;
    }
    if let Some(open) = tree.find('{') {
        let close = tree.rfind('}').expect("balanced use group");
        let inner = &tree[open + 1..close];
        for part in split_top_level_commas(inner) {
            collect_use_leaves(part, out);
        }
    } else {
        let leaf = tree.rsplit("::").next().unwrap_or(tree).trim();
        // handle `name as alias` if a future edit adds one
        let leaf = leaf.split_whitespace().last().unwrap_or(leaf);
        if !leaf.is_empty() {
            out.insert(leaf.to_string());
        }
    }
}

/// The identifier set of every root `pub use` statement in lib.rs.
fn root_pub_use_identifiers(lib_code: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let tokens = words(lib_code);
    let mut i = 0;
    while i + 1 < tokens.len() {
        let (word, _, end) = tokens[i];
        let (next_word, next_start, next_end) = tokens[i + 1];
        if word == "pub" && next_word == "use" && lib_code[end..next_start].trim().is_empty() {
            let body_start = next_end;
            let Some(semi) = lib_code[body_start..].find(';') else {
                panic!("root `pub use` statement is missing its `;`");
            };
            collect_use_leaves(&lib_code[body_start..body_start + semi], &mut out);
            i += 2;
            continue;
        }
        i += 1;
    }
    out
}

#[test]
fn lib_declares_no_public_modules() {
    let lib = src_root().join("lib.rs");
    let text = std::fs::read_to_string(&lib).expect("read lib.rs");
    let code = code_only(&text);
    let tokens = words(&code);
    let mut hits = Vec::new();
    for pair in tokens.windows(2) {
        if pair[0].0 == "pub" && pair[1].0 == "mod" {
            hits.push(format!(
                "{}:{}: `pub mod`",
                lib.display(),
                line_of(&code, pair[0].1)
            ));
        }
    }
    assert!(
        hits.is_empty(),
        "every compiler module must be private; found:\n{}",
        hits.join("\n")
    );
}

#[test]
fn internal_files_keep_visibility_private() {
    let mut hits = Vec::new();
    for file in internal_files() {
        let text = std::fs::read_to_string(&file).expect("read src file");
        let code = code_only(&text);
        for (offset, why) in bare_pub_hits(&code) {
            hits.push(format!(
                "{}:{}: {why}",
                file.display(),
                line_of(&code, offset)
            ));
        }
    }
    assert!(
        hits.is_empty(),
        "internal implementation files must declare no bare `pub` items/fields \
         (only `pub(crate)`/`pub(super)`/private):\n{}",
        hits.join("\n")
    );
}

#[test]
fn compile_program_pre_is_gone() {
    let mut hits = Vec::new();
    for file in src_files() {
        let text = std::fs::read_to_string(&file).expect("read src file");
        let code = strip_comments(&text);
        if code.contains("compile_program_pre") {
            hits.push(format!("{}: compile_program_pre", file.display()));
        }
    }
    assert!(
        hits.is_empty(),
        "the retired raw phase helper `compile_program_pre` must not appear in src:\n{}",
        hits.join("\n")
    );
}

/// The one-shot compile law: `Compiler` is a pure builder with no `load`
/// door; the only `load` functions in `src/` are the crate-private
/// package-table and package loads below it.
#[test]
fn compiler_has_no_load_door() {
    let mut hits = Vec::new();
    for file in src_files() {
        let text = std::fs::read_to_string(&file).expect("read src file");
        let code = code_only(&text);
        let tokens = words(&code);
        for (i, (word, start, _)) in tokens.iter().enumerate() {
            if *word != "fn" {
                continue;
            }
            let Some((name, _, _)) = tokens.get(i + 1) else {
                continue;
            };
            if *name != "load" {
                continue;
            }
            let prev = i.checked_sub(1).map(|j| tokens[j].0);
            if prev != Some("crate") {
                hits.push(format!(
                    "{}:{}: `load` must stay crate-private (found `{prev:?} fn load`)",
                    file.display(),
                    line_of(&code, *start)
                ));
            }
        }
    }
    assert!(
        hits.is_empty(),
        "the only `load` entries are the crate-private package/table loads:\n{}",
        hits.join("\n")
    );
    let session = src_root().join("session/mod.rs");
    let text = std::fs::read_to_string(&session).expect("read session/mod.rs");
    let code = code_only(&text);
    let load_at = code.find("fn load").expect("PackageTable::load stays");
    let impl_at = code
        .find("impl Compiler")
        .expect("the Compiler builder impl exists");
    assert!(
        load_at < impl_at && !code[impl_at..].contains("fn load"),
        "`Compiler` must have no `load` door — the only `load` is the crate-private PackageTable::load"
    );
}

#[test]
fn root_public_face_is_exact() {
    let lib = src_root().join("lib.rs");
    let text = std::fs::read_to_string(&lib).expect("read lib.rs");
    let code = code_only(&text);
    let actual = root_pub_use_identifiers(&code);
    let expected: BTreeSet<String> = EXPECTED_ROOT_PUB_USE
        .iter()
        .map(|name| (*name).to_string())
        .collect();
    let missing: Vec<&String> = expected.difference(&actual).collect();
    let extra: Vec<&String> = actual.difference(&expected).collect();
    assert!(
        missing.is_empty() && extra.is_empty(),
        "the root `pub use` identifier set drifted from the compiler class-face contract:\n\
         missing: {missing:?}\n\
         extra: {extra:?}"
    );
}

/// The provider-kind vocabulary has ONE typed home (`rut-abi::provider`):
/// the compiler re-exports the one `ProviderKind` enum and declares no
/// second kind/parser of its own; the retired static Rust-host injection
/// doors never return to the compiler face.
#[test]
fn provider_kind_has_one_home_and_no_static_host_rails() {
    let mut hits = Vec::new();
    for file in src_files() {
        let text = std::fs::read_to_string(&file).expect("read src file");
        let code = code_only(&text);
        for banned in [
            "HostPkg",
            "HostRegistry",
            "with_hosts",
            "pkg_fn!",
            "enum ProviderKind",
        ] {
            if let Some(at) = code.find(banned) {
                hits.push(format!(
                    "{}:{}: `{banned}`",
                    file.display(),
                    line_of(&code, at)
                ));
            }
        }
    }
    assert!(
        hits.is_empty(),
        "the compiler defines no second provider kind and keeps no old static \
         host injection rail:\n{}",
        hits.join("\n")
    );
    let manifest = code_only(
        &std::fs::read_to_string(src_root().join("manifest.rs")).expect("read manifest.rs"),
    );
    assert!(
        manifest.contains("pub use rut_abi::provider::ProviderKind;"),
        "the compiler manifest module re-exports the one `rut-abi` ProviderKind"
    );
    let lib = code_only(&std::fs::read_to_string(src_root().join("lib.rs")).expect("read lib.rs"));
    assert!(
        root_pub_use_identifiers(&lib).contains("ProviderKind"),
        "the compiler root face re-exports the one ProviderKind"
    );
}

/// The module vocabulary spells `Module` in full: no type declared under
/// `src/` is named `Mod…`. Foreign spellings (`Op::ModI`, `ItemRef::ModDecl`)
/// are uses, not declarations, and never trip this.
#[test]
fn declared_types_spell_module_in_full() {
    let mut hits = Vec::new();
    for file in src_files() {
        let text = std::fs::read_to_string(&file).expect("read src file");
        let code = code_only(&text);
        let tokens = words(&code);
        for pair in tokens.windows(2) {
            let (keyword, start, _) = pair[0];
            let (name, _, _) = pair[1];
            if matches!(keyword, "struct" | "enum" | "type" | "trait")
                && name.starts_with("Mod")
                && !name.starts_with("Module")
            {
                hits.push(format!(
                    "{}:{}: `{keyword} {name}`",
                    file.display(),
                    line_of(&code, start)
                ));
            }
        }
    }
    assert!(
        hits.is_empty(),
        "the module vocabulary spells `Module` in full — abbreviated type names:\n{}",
        hits.join("\n")
    );
}
