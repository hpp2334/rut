//! Phase 2's typed-IR vocabulary gate: the IR names no machine
//! vocabulary, and its `Kind` variants are exactly the AST's
//! expression and statement inventory.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

fn crate_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).to_path_buf()
}

fn workspace_root() -> PathBuf {
    crate_root().join("../..")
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
                } else if n == '\n' {
                    out.push('\n');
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

fn words(code: &str) -> Vec<&str> {
    code.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .filter(|w| !w.is_empty())
        .collect()
}

fn enum_variants(code: &str, header: &str) -> BTreeSet<String> {
    let at = code
        .find(header)
        .unwrap_or_else(|| panic!("missing `{header}`"));
    let open = code[at..].find('{').expect("enum brace") + at;
    let bytes = code.as_bytes();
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
    let body = &code[open + 1..close];
    let mut out = BTreeSet::new();
    for line in body.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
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

#[test]
fn typed_names_no_machine_vocabulary() {
    let forbidden = ["Op", "Reg", "Label", "Doc", "Ast"];
    let mut failures = Vec::new();
    for file in rs_files(&crate_root().join("src").join("typed")) {
        let text = std::fs::read_to_string(&file).expect("read typed file");
        let code = code_only(&text);
        for word in words(&code) {
            if forbidden.contains(&word) {
                failures.push(format!("{}: forbidden word `{word}`", file.display()));
            }
        }
    }
    assert!(
        failures.is_empty(),
        "the typed IR names no compiled-op/register/label/doc/tree vocabulary:\n{}",
        failures.join("\n")
    );
}

#[test]
fn typed_inventory_is_the_ast_inventory() {
    let ast = workspace_root().join("crates/rut-ast/src/ast");
    let expr_src =
        code_only(&std::fs::read_to_string(ast.join("expr/mod.rs")).expect("read ast expr module"));
    let stmt_src =
        code_only(&std::fs::read_to_string(ast.join("stmt/mod.rs")).expect("read ast stmt module"));
    let ir_src = code_only(
        &std::fs::read_to_string(crate_root().join("src/typed/ir.rs")).expect("read typed ir"),
    );
    let kind = enum_variants(&ir_src, "pub(crate) enum Kind {");
    let mut expected = BTreeSet::new();
    for v in enum_variants(&expr_src, "pub enum ExprRef {") {
        let mapped = match v.as_str() {
            "Self_" => "SelfExpr".to_string(),
            "If" => "IfExpr".to_string(),
            "Error" => "ErrorExpr".to_string(),
            other => other.to_string(),
        };
        expected.insert(mapped);
    }
    for v in enum_variants(&stmt_src, "pub enum StmtRef {") {
        let mapped = match v.as_str() {
            "If" => "IfStmt".to_string(),
            "Expr" => "ExprStmt".to_string(),
            "Error" => "ErrorStmt".to_string(),
            other => other.to_string(),
        };
        expected.insert(mapped);
    }
    assert!(kind.contains("Assert"), "the Assert row is present");
    expected.insert("RuntimeIntrinsic".to_string());
    assert_eq!(
        kind, expected,
        "the typed-IR Kind variants must be exactly the AST's inventory plus the compiler-inserted RuntimeIntrinsic node"
    );
}
