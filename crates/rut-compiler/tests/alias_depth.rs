//! The alias-depth law: acyclic alias chains expand iteratively to any
//! legal length without host recursion, recursive aliases diagnose once at
//! the alias declaration, and structural depth accumulated through alias
//! targets still hits the shared `nesting too deep` cap once.

mod common;
use common::TestPkg;
use rut_compiler::{Compilation, Spec};

fn compile(src: &str) -> Compilation {
    let spec = Spec::new("test", 0);
    let pkg = TestPkg::new("test", 0, src);
    common::compile(&[pkg], &spec)
}

fn chain_source(n: usize) -> String {
    let mut src = String::new();
    for i in 0..n - 1 {
        src.push_str(&format!("type T{i} = T{};\n", i + 1));
    }
    src.push_str(&format!("type T{} = int32;\n", n - 1));
    src.push_str("offer function main() -> int32 { let v: T0 = 7; return v; }\n");
    src
}

#[test]
fn acyclic_alias_chains_compile_without_stack_overflow() {
    for n in [1000usize, 5000] {
        let out = compile(&chain_source(n));
        assert!(out.diags().is_empty(), "n={n}: {:?}", out.diags());
        assert!(out.emit_wasm().is_ok(), "n={n}: emit must succeed");
    }
}

#[test]
fn recursive_alias_is_one_located_diagnostic() {
    for src in [
        "type A = B;\ntype B = A;\noffer function main() -> int32 { return 0; }\n",
        "type A = A;\noffer function main() -> int32 { return 0; }\n",
    ] {
        let out = compile(src);
        let recursive: Vec<_> = out
            .diags()
            .iter()
            .filter(|d| d.message.contains("recursive type alias"))
            .collect();
        assert_eq!(recursive.len(), 1, "{src:?}: {:?}", out.diags());
        assert!(
            recursive[0].message.contains("recursive type alias `A`"),
            "{:?}",
            recursive[0]
        );
        // The row anchors on the re-entered alias declaration `type A = ...;`.
        assert_eq!(
            (recursive[0].start, recursive[0].end),
            (0, 11),
            "{:?}",
            recursive[0]
        );
        assert_eq!(out.diags().len(), 1, "{src:?}: {:?}", out.diags());
    }
}

#[test]
fn structural_depth_accumulates_across_alias_targets() {
    let mut src = String::new();
    let n = 200usize;
    for i in 0..n {
        src.push_str(&format!("type A{i} = ?A{};\n", i + 1));
    }
    src.push_str(&format!("type A{n} = int32;\n"));
    src.push_str("offer function main() -> int32 { return 0; }\n");
    let out = compile(&src);
    let depth: Vec<_> = out
        .diags()
        .iter()
        .filter(|d| d.message == "nesting too deep")
        .collect();
    assert_eq!(depth.len(), 1, "{:?}", out.diags());
    assert_eq!(out.diags().len(), 1, "{:?}", out.diags());
}
