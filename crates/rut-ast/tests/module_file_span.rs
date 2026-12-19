//! A position knows its module file — on a package's `ModuleFiles` map:
//! every node through the store's tag, every name through its own.

use rut_ast::lexer::span::Span;
use rut_ast::{Doc, Interner, ItemRef, ModuleFileId, ModuleFileSrc, ModuleFiles, ParamRef};

fn module_file(key: &str, src: &str) -> ModuleFileSrc {
    ModuleFileSrc {
        key: key.to_string(),
        src: src.to_string(),
    }
}

fn parse(files: Vec<ModuleFileSrc>) -> ModuleFiles {
    ModuleFiles::parse(files, &mut Interner::new())
}

/// every `Name` on a fn item: its own, its generics', its params'
fn names_of(it: &ItemRef, ast: &rut_ast::Ast) -> Vec<rut_ast::Name> {
    let ItemRef::Fn(h) = it else {
        return Vec::new();
    };
    let d = h.get(ast);
    let mut v = vec![d.name];
    v.extend(d.generics.iter().copied());
    for p in &d.params {
        if let ParamRef::Param(pd) = p {
            v.push(pd.get(ast).name);
        }
    }
    v
}

#[test]
fn every_node_and_name_knows_its_module_file() {
    let files = parse(vec![
        module_file("", "mod a;\nmod b;\n"),
        module_file("a", "pub fn a_fn(a_p: i64) -> i64 { return a_p; }\n"),
        module_file("b", "pub fn b_fn<T>(b_p: T) {}\n"),
    ]);
    let ast = files.ast();
    let keys: Vec<&str> = files.keys().collect();
    assert_eq!(keys, vec!["", "a", "b"], "row 0 is the root file");
    assert_eq!(
        ast.root().module_file_span(ast).module_file,
        ModuleFileId::ROOT,
        "the root module is the root module file's"
    );
    for it in ast.root().items(ast) {
        // the tag names the row whose range holds the bytes
        let id = it.module_file_span(ast).module_file;
        let fs = files.module_file_span(id);
        assert!(
            fs.lo <= it.span(ast).lo && it.span(ast).hi <= fs.hi,
            "item at {:?}",
            it.span(ast)
        );
        assert_eq!(
            it.module_file_span(ast).span(),
            it.span(ast),
            "the same bytes"
        );
        for n in names_of(it, ast) {
            assert_eq!(
                n.module_file, id,
                "a name is minted in its item's module file"
            );
            assert_eq!(
                n.module_file_span(),
                it.any().at(ast, n.span),
                "and `at` spells the same position"
            );
            assert!(
                !files.text(n.module_file_span()).is_empty(),
                "a name's text rides its module file"
            );
        }
    }
}

#[test]
fn a_position_is_its_range_in_its_module_file() {
    let files = parse(vec![
        module_file("", ""),
        module_file("a", "pub fn a_fn() {}\n"),
    ]);
    let ast = files.ast();
    let ItemRef::Fn(h) = ast.root().items(ast)[0] else {
        panic!("the fn")
    };
    let at = h.at(ast, Span::new(4, 6));
    assert_eq!(at.module_file, ModuleFileId(1));
    assert_eq!((at.lo, at.hi), (4, 6), "the bytes are the range given");
    assert_eq!(
        at.range(7, 9),
        h.at(ast, Span::new(7, 9)),
        "`range` keeps the module file"
    );
    assert_eq!(h.module_file(ast), h.module_file_span(ast).module_file);
}

#[test]
fn a_single_file_docs_positions_are_the_root_module_file() {
    let mut names = Interner::new();
    let mut doc = Doc::parse("pub fn f(p: i64) {}".to_string(), &mut names);
    for edited in [false, true] {
        if edited {
            // a fresh subtree lands through the edit lane — stamped the same
            doc.edit(
                rut_ast::lexer::source::Edit {
                    start: 18,
                    old_end: 18,
                    text: " let q = p;".to_string(),
                },
                &mut names,
            );
        }
        let ast = doc.ast();
        assert_eq!(
            ast.root().module_file_span(ast).module_file,
            ModuleFileId::ROOT
        );
        for it in ast.root().items(ast) {
            assert_eq!(
                it.module_file_span(ast).module_file,
                ModuleFileId::ROOT,
                "item at {:?}",
                it.span(ast)
            );
            for n in names_of(it, ast) {
                assert_eq!(n.module_file, ModuleFileId::ROOT);
            }
        }
    }
}
