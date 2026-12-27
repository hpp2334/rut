//! Phase 1's key-algebra gate: the source pins and the public-driver
//! behaviour pins. The source half walks this crate's `src` and every
//! workspace crate's `src` for the key laws; the behaviour half drives
//! the public `Compiler` door and reads the linked `Program`.

use std::path::{Path, PathBuf};

use rut_compiler::{Compiler, Manifest, ModuleSource, Spec, StagedPkg};
use rut_ir::types::{TyKind, TY_I32, TY_OPT_I32};

fn workspace_root() -> PathBuf {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    std::fs::canonicalize(&root).expect("workspace root")
}

fn compiler_src() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("src")
}

fn rs_files(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).expect("read source dir") {
            let path = entry.expect("source dir entry").path();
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

fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()))
}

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

fn brace_body(code: &str, open: usize) -> &str {
    assert_eq!(code.as_bytes()[open], b'{');
    let mut depth = 1usize;
    let mut i = open + 1;
    let bytes = code.as_bytes();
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
    &code[open..]
}

fn fn_body<'a>(code: &'a str, needle: &str) -> &'a str {
    let at = code
        .find(needle)
        .unwrap_or_else(|| panic!("`{needle}` is missing"));
    let open = code[at..].find('{').expect("a function body") + at;
    brace_body(code, open)
}

fn struct_body<'a>(code: &'a str, name: &str) -> &'a str {
    let needle = format!("struct {name} {{");
    let at = code
        .find(&needle)
        .unwrap_or_else(|| panic!("`{needle}` is missing"));
    let open = code[at..].find('{').expect("a struct body") + at;
    brace_body(code, open)
}

#[test]
fn no_canonicalizer_exists_and_no_optional_boot_id_is_a_fixed_key() {
    let compiler = compiler_src();
    for file in rs_files(&compiler) {
        let code = code_only(&read(&file));
        assert!(
            !code.contains("fn canonical"),
            "{}: a canonicalizer is forbidden — the key variants are the one spelling",
            file.display()
        );
    }
    let root = workspace_root();
    let mut crates: Vec<PathBuf> = std::fs::read_dir(root.join("crates"))
        .expect("read crates dir")
        .map(|e| e.expect("crates entry").path())
        .filter(|p| p.is_dir())
        .collect();
    crates.sort();
    for dir in crates {
        let src = dir.join("src");
        if !src.is_dir() {
            continue;
        }
        for file in rs_files(&src) {
            let text = read(&file);
            assert!(
                !text.contains("Fixed(TY_OPT_"),
                "{}: an optional boot row is never a Fixed key",
                file.display()
            );
        }
    }
}

#[test]
fn keys_boot_seeding_and_key_of_cover_both_shapes() {
    let path = compiler_src().join("pkg/state/keys.rs");
    let raw = read(&path);
    let code = code_only(&raw);
    assert!(
        code.contains("crate::keyed"),
        "pkg/state/keys.rs names crate::keyed"
    );
    assert!(
        !code.contains("crate::graph"),
        "pkg/state/keys.rs never names crate::graph"
    );
    let boot = fn_body(&code, "fn boot(");
    assert!(
        boot.contains("BOOT_LEN")
            && boot.contains("TyKind::Opt")
            && boot.contains("TypeKey::Opt")
            && boot.contains("TypeKey::Fixed"),
        "the boot seed writes both shapes: Fixed(id) for non-optional rows, \
         Opt(Fixed(e)) for optional rows"
    );
    let record = fn_body(&code, "fn record(");
    assert!(
        record.contains("debug_assert!") && record.contains("OPT_ROWS"),
        "Keys::record checks the optional boot rows in debug builds"
    );
    assert!(
        !code.contains("TY_OPT_"),
        "Keys::record spells no optional boot id"
    );
    let key_of = fn_body(&code, "fn key_of(");
    assert!(
        key_of.contains("BOOT_LEN")
            && key_of.contains("TyKind::Opt")
            && key_of.contains("TypeKey::Opt")
            && key_of.contains("TypeKey::Fixed"),
        "Types::key_of keeps its boot arm total for both boot shapes"
    );
}

#[test]
fn every_local_creation_door_mints_a_binding() {
    let path = compiler_src().join("pkg/body/fn_scope.rs");
    let code = code_only(&read(&path));
    let local = struct_body(&code, "Local");
    assert!(
        local.contains("binding: BindingId"),
        "Local carries a BindingId"
    );
    assert!(
        code.contains("fn next_binding("),
        "the frame owns one binding-ordinal counter"
    );
    let bind = fn_body(&code, "fn bind(");
    assert!(
        bind.contains("next_binding"),
        "FnScope::bind mints a binding"
    );
    assert!(
        code.contains("fn push_child(") && code.contains("fn pop_child("),
        "the frame chain pushes and pops child frames"
    );
    let bind_local = fn_body(&code, "fn bind_local(");
    assert!(
        bind_local.contains(".bind("),
        "bind_local goes through the frame's bind door"
    );
    let mut literal_count = 0;
    let mut from = 0;
    while let Some(at) = code[from..].find("Local {") {
        let open = from + at + "Local ".len();
        if code[..from + at].trim_end().ends_with("impl")
            || code[..from + at].trim_end().ends_with("struct")
        {
            from = open + 1;
            continue;
        }
        let body = brace_body(&code, open);
        literal_count += 1;
        assert!(
            body.contains("binding"),
            "a Local literal omits its binding: {body}"
        );
        from = open + 1;
    }
    assert!(
        literal_count >= 1,
        "the frame bind is walked: {literal_count}"
    );
    for body in [bind_local] {
        let mut from = 0;
        while let Some(at) = body[from..].find("Local {") {
            let open = from + at + "Local ".len();
            let lit = brace_body(body, open);
            assert!(lit.contains("binding"), "a bind_local push omits binding");
            from = open + 1;
        }
    }
}

#[test]
fn optional_i32_keeps_its_boot_row_and_label() {
    let src = r#"
export function maybe(flag: bool) -> ?i32 {
    if (flag) {
        return 7;
    }
    return nil;
}

offer function main() -> i64 {
    let x: ?i32 = maybe(true);
    return 0;
}
"#;
    let spec = Spec::of("keyed", 1).expect("a package name");
    let mut compiler = Compiler::new();
    compiler.add_pkg(StagedPkg {
        spec: spec.clone(),
        files: vec![ModuleSource::root(src.to_string())],
        manifest: Manifest::lib("keyed", &[]),
        declared_by: None,
        engine_builtin: false,
    });
    let out = compiler.compile(&spec).graph;
    assert!(
        out.diags.is_empty(),
        "the fixture compiles: {:?}",
        out.diags.iter().map(|d| &d.msg).collect::<Vec<_>>()
    );
    let program = out.program.expect("a linked program");
    assert_eq!(program.type_name(TY_OPT_I32), "?i32");
    match program.types.kind(TY_OPT_I32) {
        TyKind::Opt { elem } => assert_eq!(*elem, TY_I32),
        other => panic!("?i32 must be the boot Opt row, got {other:?}"),
    }
    let maybe = program
        .funcs
        .iter()
        .find_map(|f| match f {
            rut_ir::program::Func::Rut(fc) if fc.name.as_ref() == "maybe" => Some(fc),
            _ => None,
        })
        .expect("`maybe` compiles");
    assert_eq!(maybe.ret, TY_OPT_I32);
    let named = program
        .types
        .rows
        .iter()
        .filter(|r| r.name.text.as_ref() == "?i32")
        .count();
    assert_eq!(named, 1, "the boot row is the one ?i32 row");
}
