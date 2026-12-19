//! The module-file map's pins — THE MOUNTED-DOC LAW's rut-ast half: a
//! package is a `ModuleFiles` map — `<module file key → its own Source>`
//! under one tree, never one joined text. `ModuleFiles::parse` builds one
//! store with one row per module file; each file is lexed on its own
//! buffer and parsed as its own window, and every span is file-local —
//! counted from its own module file's byte 0. The pins: the one-file
//! case is exactly `Doc::parse`; every file keeps its own normalized text
//! (the input buffer, moved not copied); an end-of-file position stays
//! in its own file; recovery, the BOM skip, and line numbering are per
//! file; a file's items are byte-for-byte its single-file parse; and the
//! map is a cold artifact (no edit door exists — the type says it).

use rut_ast::lexer::span::Span;
use rut_ast::{Doc, Interner, ItemRef, ModuleFileId, ModuleFileSpan, ModuleFileSrc, ModuleFiles};

fn module_file(key: &str, src: &str) -> ModuleFileSrc {
    ModuleFileSrc {
        key: key.to_string(),
        src: src.to_string(),
    }
}

fn parse(files: Vec<ModuleFileSrc>) -> ModuleFiles {
    ModuleFiles::parse(files, &mut Interner::new())
}

/// a file-local range as a position
fn at(files: &ModuleFiles, key: &str, lo: u32, hi: u32) -> ModuleFileSpan {
    let id = files.id(key).expect("a mounted key");
    ModuleFileSpan::new(id, lo, hi)
}

/// the items of one module file, by their own text
fn item_texts(files: &ModuleFiles, key: &str) -> Vec<String> {
    let ast = files.ast();
    let id = files.id(key).expect("a mounted key");
    ast.root()
        .items(ast)
        .iter()
        .filter(|it| it.module_file_span(ast).module_file == id)
        .map(|it| files.text(it.module_file_span(ast)).to_string())
        .collect()
}

const SRC: &str = "// the answer\nconst ANSWER = 42;\n\noffer fn main() -> nil {\n    let s = \"hi\";\n    print(s);\n}\n";

#[test]
fn one_file_is_parse() {
    let srcs = [
        SRC.to_string(),
        String::new(),
        "fn f() {\r\n    let x = 1;\r\n}\r\n".to_string(),
        "let = ;".to_string(),
    ];
    for src in srcs {
        let one = parse(vec![module_file("", &src)]);
        let cold = Doc::parse(src, &mut Interner::new());
        let (oa, ca) = (one.ast(), cold.ast());
        // the same flat panel (a map's rows are keyed, a doc's are not)
        let panel = |ast: &rut_ast::Ast| {
            ast.errors()
                .iter()
                .map(|d| (d.span, d.msg.clone()))
                .collect::<Vec<_>>()
        };
        assert_eq!(panel(oa), panel(ca), "flat panel");
        assert_eq!(
            one.text(one.module_file_span(ModuleFileId::ROOT)),
            cold.text(cold.span()),
            "text"
        );
        assert_eq!(item_texts(&one, ""), {
            cold.ast()
                .root()
                .items(ca)
                .iter()
                .map(|it| cold.text(it.span(ca)).to_string())
                .collect::<Vec<_>>()
        });
        // byte by byte, the same deepest node — kind and span
        for i in 0..=cold.len() {
            assert_eq!(
                oa.node_at(i).map(|h| (h.kind, h.span(oa))),
                ca.node_at(i).map(|h| (h.kind, h.span(ca))),
                "the node at byte {i}"
            );
        }
        assert_eq!(
            one.keys().collect::<Vec<_>>(),
            vec![""],
            "one file, keyed \"\""
        );
    }
}

#[test]
fn an_empty_file_list_is_one_empty_file() {
    let files = parse(Vec::new());
    assert!(files.ast().is_clean());
    assert_eq!(files.keys().collect::<Vec<_>>(), vec![""]);
    assert_eq!(
        files.module_file_span(ModuleFileId::ROOT),
        ModuleFileSpan::new(ModuleFileId::ROOT, 0, 0)
    );
    assert_eq!(files.text(files.module_file_span(ModuleFileId::ROOT)), "");
}

#[test]
fn each_file_keeps_its_own_normalized_text() {
    let files = parse(vec![
        module_file("a", "fn a() {}\r\nfn c() {}\r\n"),
        module_file("b", "fn b() {}\n"),
    ]);
    assert_eq!(
        files.text(files.module_file_span(files.id("a").unwrap())),
        "fn a() {}\nfn c() {}\n"
    );
    assert_eq!(
        files.text(files.module_file_span(files.id("b").unwrap())),
        "fn b() {}\n"
    );
    assert!(files.ast().is_clean());
    // every item reads its own file's spelling
    assert_eq!(item_texts(&files, "a"), vec!["fn a() {}", "fn c() {}"]);
    assert_eq!(item_texts(&files, "b"), vec!["fn b() {}"]);
}

#[test]
fn bytes_move_into_the_map_uncopied() {
    // LF-clean inputs move through the lex untouched: the map's row IS
    // the caller's buffer (same allocation), for the one-file door and
    // for every file of a package alike
    let a = "fn a() {}\nfn more() {}\n".to_string();
    let b = "// a comment too\npub fn b() -> i64 {\n    return 1;\n}\n".to_string();
    let (pa, pb) = (a.as_ptr(), b.as_ptr());
    assert_ne!(pa as usize, pb as usize, "the fixture buffers are distinct");
    let files = parse(vec![
        ModuleFileSrc {
            key: "a".to_string(),
            src: a,
        },
        ModuleFileSrc {
            key: "b".to_string(),
            src: b,
        },
    ]);
    assert_eq!(
        files
            .text(files.module_file_span(files.id("a").unwrap()))
            .as_ptr(),
        pa
    );
    assert_eq!(
        files
            .text(files.module_file_span(files.id("b").unwrap()))
            .as_ptr(),
        pb
    );
    // the one-file door moves its buffer the same way
    let own = "fn alone() {}\n".to_string();
    let po = own.as_ptr();
    let single = Doc::parse(own, &mut Interner::new());
    assert_eq!(single.text(single.span()).as_ptr(), po);
}

#[test]
fn an_eof_diag_is_its_own_files() {
    // `return` with nothing after it: the diag sits ON the file's
    // end-of-file position `[len, len)` — the same offset the next file's
    // first token has in ITS file
    let a = "pub fn f() { return";
    let files = parse(vec![
        module_file("a", a),
        module_file("b", "pub fn g() {}\n"),
    ]);
    let errors = files.ast().errors();
    assert!(
        errors.iter().all(|e| e.span.lo == a.len() as u32),
        "the diags sit at EOF"
    );
    assert!(
        errors.iter().all(|e| e.file.as_deref() == Some("a")),
        "and are `a`'s"
    );
    assert_eq!(
        files.module_file_span(ModuleFileId(0)),
        ModuleFileSpan::new(ModuleFileId(0), 0, a.len() as u32)
    );
    assert_eq!(
        files.module_file_span(ModuleFileId(1)),
        ModuleFileSpan::new(ModuleFileId(1), 0, 14),
        "`b` counts from its own 0"
    );
    assert_eq!(files.broken_files().collect::<Vec<_>>(), vec!["a"]);
}

#[test]
fn a_trailing_line_comment_stays_in_its_file() {
    let files = parse(vec![
        module_file("a", "fn a() {}\n// tail"),
        module_file("b", "pub fn b() {}\n"),
    ]);
    assert!(files.ast().is_clean(), "{:?}", files.ast().errors());
    assert_eq!(item_texts(&files, "b"), vec!["pub fn b() {}"]);
}

#[test]
fn an_open_body_at_a_file_end_stays_in_its_file() {
    // an unclosed body at `a`'s end is the parser's mid-typing shape —
    // INCOMPLETE, no diag (exactly what a one-file parse answers). One
    // window would swallow the next files' items into it and diagnose
    // THEM; per file, `b` and `c` are parsed alone and intact
    let files = parse(vec![
        module_file("a", "pub fn broken() {"),
        module_file("b", "pub fn ok() {}\npub fn also() {}\n"),
        module_file("c", "pub fn c() {}\n"),
    ]);
    assert!(files.ast().is_clean(), "{:?}", files.ast().errors());
    assert_eq!(
        item_texts(&files, "b"),
        vec!["pub fn ok() {}", "pub fn also() {}"]
    );
    assert_eq!(item_texts(&files, "c"), vec!["pub fn c() {}"]);
    let ast = files.ast();
    let ItemRef::Fn(open) = ast.root().items(ast)[0] else {
        panic!("`a`'s item is the open fn")
    };
    assert!(ast.is_incomplete(open.any()), "the open item says so");
    assert_eq!(files.broken_files().collect::<Vec<_>>(), Vec::<&str>::new());
}

#[test]
fn recovery_ends_at_the_file_boundary() {
    // a real error inside `a`'s open body: recovery resyncs INSIDE `a`
    // and never reads a byte of `b` — every diag is `a`'s, and they are
    // exactly the one-file parse's
    let a = "pub fn broken() { let = ;";
    let files = parse(vec![
        module_file("a", a),
        module_file("b", "pub fn ok() {}\npub fn also() {}\n"),
    ]);
    let alone = Doc::parse(a.to_string(), &mut Interner::new());
    let panel = |ast: &rut_ast::Ast| {
        ast.errors()
            .iter()
            .map(|d| (d.span, d.msg.clone()))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        panel(files.ast()),
        panel(alone.ast()),
        "a's diags are a's alone"
    );
    assert_eq!(files.broken_files().collect::<Vec<_>>(), vec!["a"]);
    assert_eq!(
        item_texts(&files, "b"),
        vec!["pub fn ok() {}", "pub fn also() {}"]
    );
}

#[test]
fn a_leading_bom_is_a_document_marker_in_every_file() {
    let files = parse(vec![
        module_file("a", "fn a() {}\n"),
        module_file("b", "\u{FEFF}pub fn b() {}\n"),
    ]);
    assert!(files.ast().is_clean(), "{:?}", files.ast().errors());
    assert_eq!(item_texts(&files, "b"), vec!["pub fn b() {}"]);
}

#[test]
fn a_dangling_doc_comment_attaches_to_nothing_across_the_seam() {
    // `a` ends with a doc comment no decl follows IN THAT FILE; the
    // next file's first decl must not inherit it
    let files = parse(vec![
        module_file("a", "fn a() {}\n/// dangling\n"),
        module_file("b", "pub fn b() {}\n"),
    ]);
    assert!(files.ast().is_clean());
    let ast = files.ast();
    let ItemRef::Fn(h) = ast.root().items(ast)[1] else {
        panic!("the second item is `b`'s fn")
    };
    let f = h.get(ast);
    assert!(f.doc.is_empty(), "no doc crosses a file boundary");
}

#[test]
fn lines_number_within_each_file() {
    let a = "fn a() {\n}\n";
    let b = "fn b() {}\nfn bb() {}\n";
    let files = parse(vec![module_file("a", a), module_file("b", b)]);
    let (fa, fb) = (
        at(&files, "a", 0, a.len() as u32),
        at(&files, "b", 0, b.len() as u32),
    );
    // each file counts from its own line 0 — `a`'s three lines do not move `b`
    assert_eq!(files.line_of(fb), 0);
    assert_eq!(files.line_of(fa), 0);
    for (text, f) in [(a, fa), (b, fb)] {
        for (i, _) in text.char_indices() {
            let byte = f.range(i as u32, i as u32);
            assert!(
                files.line_start_of(byte) <= byte.lo,
                "the line holding byte {} starts before it",
                byte.lo
            );
        }
    }
    // `a`'s last (empty) line begins at `a`'s own end
    assert_eq!(files.line_start_of(fa.range(11, 11)), 11);
}

#[test]
fn a_crlf_file_does_not_shift_the_next_file() {
    // two CRLF pairs shrink by two bytes under normalization — the next
    // file counts from its own byte 0
    let files = parse(vec![
        module_file("a", "fn a() {}\r\nfn c() {}\r\n"),
        module_file("b", "pub fn b() {}\n"),
    ]);
    assert_eq!(
        files.module_file_span(ModuleFileId(0)),
        ModuleFileSpan::new(ModuleFileId(0), 0, 20)
    );
    assert_eq!(
        files.module_file_span(ModuleFileId(1)),
        ModuleFileSpan::new(ModuleFileId(1), 0, 14)
    );
    assert_eq!(item_texts(&files, "b"), vec!["pub fn b() {}"]);
}

#[test]
fn each_file_is_exactly_its_single_file_parse() {
    let files = [
        module_file("", "mod a;\n\noffer fn main() {\n    a::ok();\n}\n"),
        module_file("a", "pub fn ok() {}\n"),
        module_file("b", "pub fn broken() { let = ;"),
    ];
    let map = parse(files.iter().map(|f| module_file(&f.key, &f.src)).collect());
    for (i, f) in files.iter().enumerate() {
        let id = ModuleFileId(i as u32);
        assert_eq!(map.id(&f.key), Some(id));
        let solo = Doc::parse(f.src.to_string(), &mut Interner::new());
        // the same items, at the same file-local spans
        let (ma, sa) = (map.ast(), solo.ast());
        let got: Vec<(String, Span)> = ma
            .root()
            .items(ma)
            .iter()
            .filter(|it| it.module_file_span(ma).module_file == id)
            .map(|it| (map.text(it.module_file_span(ma)).to_string(), it.span(ma)))
            .collect();
        let want: Vec<(String, Span)> = sa
            .root()
            .items(sa)
            .iter()
            .map(|it| (solo.text(it.span(sa)).to_string(), it.span(sa)))
            .collect();
        assert_eq!(got, want, "{}", f.key);
        // and the same diagnostics
        let got: Vec<(Span, String)> = map
            .ast()
            .errors()
            .iter()
            .filter(|d| d.file.as_deref() == Some(f.key.as_str()))
            .map(|d| (d.span, d.msg.clone()))
            .collect();
        let want: Vec<(Span, String)> = solo
            .ast()
            .errors()
            .iter()
            .map(|d| (d.span, d.msg.clone()))
            .collect();
        assert_eq!(got, want, "{}", f.key);
    }
}

#[test]
fn files_lists_every_key_in_mount_order() {
    let files = parse(vec![
        module_file("", "fn a() {}\n"),
        module_file("b", "fn b() {}\n"),
        module_file("c/d", "fn d() {}\n"),
    ]);
    assert_eq!(files.keys().collect::<Vec<_>>(), vec!["", "b", "c/d"]);
    assert_eq!(files.broken_files().collect::<Vec<_>>(), Vec::<&str>::new());
    assert!(files.id("nope").is_none());
}

#[test]
fn broken_files_names_each_dirty_file_once() {
    let files = parse(vec![
        module_file("a", "pub const"),
        module_file("b", "fn ok() {}"),
        module_file("c", "}}}"),
        module_file("d", "fn fine() {}"),
    ]);
    let broken = files.broken_files().collect::<Vec<_>>();
    assert_eq!(broken, vec!["a", "c"]);
    assert_eq!(item_texts(&files, "d"), vec!["fn fine() {}"]);
}
