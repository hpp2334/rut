//! The multi-file doc's pins — THE MOUNTED-DOC LAW's rut-ast half: a
//! doc ADDRESSES its files, it never joins them. `Doc::parse_files`
//! builds one store over one address space with one segment per file;
//! each file is lexed on its own buffer and parsed as its own window.
//! The pins: the one-file case is exactly `Doc::parse`; every file keeps
//! its own normalized text (the input buffer, moved not copied); the
//! one-byte seam keeps a file's end-of-file position clear of the next
//! file's first token; recovery, the BOM skip, and line numbering are
//! per file; and the edit lane refuses a multi-file doc.

use rut_ast::lexer::source::{Edit, FileSrc};
use rut_ast::lexer::span::Span;
use rut_ast::{AstPrinter, Doc, Interner, ItemRef};

fn file(key: &str, src: &str) -> FileSrc {
    FileSrc {
        key: key.to_string(),
        src: src.to_string(),
    }
}

fn parse(files: Vec<FileSrc>) -> Doc {
    Doc::parse_files(files, &mut Interner::new())
}

/// the items of one file, by their own text
fn item_texts(doc: &Doc, key: &str) -> Vec<String> {
    let ast = doc.ast();
    ast.root()
        .items(ast)
        .iter()
        .filter(|it| doc.file_of(it.span(ast).lo) == key)
        .map(|it| doc.text(it.span(ast)).to_string())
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
        let one = parse(vec![file("", &src)]);
        let cold = Doc::parse(src, &mut Interner::new());
        assert_eq!(
            AstPrinter::json_of(&one),
            AstPrinter::json_of(&cold),
            "tree"
        );
        assert_eq!(one.ast().errors(), cold.ast().errors(), "flat panel");
        assert_eq!(one.text(one.span()), cold.text(cold.span()), "text");
        assert_eq!(
            one.tokens_in(one.span()),
            cold.tokens_in(cold.span()),
            "tokens"
        );
        assert_eq!(one.len(), cold.len(), "length");
        assert_eq!(
            one.files().collect::<Vec<_>>(),
            vec![""],
            "one file, keyed \"\""
        );
        assert_eq!(one.file_of(one.len()), "", "every byte is the one file's");
    }
}

#[test]
fn an_empty_file_list_is_one_empty_file() {
    let doc = parse(Vec::new());
    assert!(doc.ast().is_clean());
    assert_eq!(doc.files().collect::<Vec<_>>(), vec![""]);
    assert_eq!(doc.len(), 0);
}

#[test]
fn each_file_keeps_its_own_normalized_text() {
    let doc = parse(vec![
        file("a", "fn a() {}\r\nfn c() {}\r\n"),
        file("b", "fn b() {}\n"),
    ]);
    assert_eq!(
        doc.text(doc.file_span("a").unwrap()),
        "fn a() {}\nfn c() {}\n"
    );
    assert_eq!(doc.text(doc.file_span("b").unwrap()), "fn b() {}\n");
    assert!(doc.ast().is_clean());
    // every item reads its own file's spelling
    assert_eq!(item_texts(&doc, "a"), vec!["fn a() {}", "fn c() {}"]);
    assert_eq!(item_texts(&doc, "b"), vec!["fn b() {}"]);
}

#[test]
fn bytes_move_into_the_doc_uncopied() {
    // LF-clean inputs move through the lex untouched: the doc's segment
    // IS the caller's buffer (same allocation), for the one-file door
    // and for every file of a multi-file doc alike
    let a = "fn a() {}\nfn more() {}\n".to_string();
    let b = "// a comment too\npub fn b() -> i64 {\n    return 1;\n}\n".to_string();
    let (pa, pb) = (a.as_ptr(), b.as_ptr());
    assert_ne!(pa as usize, pb as usize, "the fixture buffers are distinct");
    let doc = parse(vec![
        FileSrc {
            key: "a".to_string(),
            src: a,
        },
        FileSrc {
            key: "b".to_string(),
            src: b,
        },
    ]);
    assert_eq!(doc.text(doc.file_span("a").unwrap()).as_ptr(), pa);
    assert_eq!(doc.text(doc.file_span("b").unwrap()).as_ptr(), pb);
    // the one-file door moves its buffer the same way
    let own = "fn alone() {}\n".to_string();
    let po = own.as_ptr();
    let single = Doc::parse(own, &mut Interner::new());
    assert_eq!(single.text(single.span()).as_ptr(), po);
}

#[test]
fn the_seam_keeps_an_eof_diag_in_its_own_file() {
    // `return` with nothing after it: the diag sits ON the file's
    // end-of-file position `[len, len)` — the same offset the next
    // file's first token would have without the seam
    let a = "pub fn f() { return";
    let doc = parse(vec![file("a", a), file("b", "pub fn g() {}\n")]);
    let errors = doc.ast().errors();
    assert!(
        errors.iter().all(|e| e.span.lo == a.len() as u32),
        "the diags sit at EOF"
    );
    assert_eq!(
        doc.file_of(a.len() as u32),
        "a",
        "the EOF byte is still `a`'s"
    );
    assert_eq!(doc.broken_files().collect::<Vec<_>>(), vec!["a"]);
    assert_eq!(doc.file_of(doc.file_span("b").unwrap().lo), "b");
    assert_eq!(
        doc.file_start(doc.file_span("b").unwrap().lo),
        doc.file_span("a").unwrap().hi + 1
    );
}

#[test]
fn a_trailing_line_comment_stays_in_its_file() {
    let doc = parse(vec![
        file("a", "fn a() {}\n// tail"),
        file("b", "pub fn b() {}\n"),
    ]);
    assert!(doc.ast().is_clean(), "{:?}", doc.ast().errors());
    assert_eq!(item_texts(&doc, "b"), vec!["pub fn b() {}"]);
}

#[test]
fn an_open_body_at_a_file_end_stays_in_its_file() {
    // an unclosed body at `a`'s end is the parser's mid-typing shape —
    // INCOMPLETE, no diag (exactly what a one-file parse answers). One
    // window would swallow the next files' items into it and diagnose
    // THEM; per file, `b` and `c` are parsed alone and intact
    let doc = parse(vec![
        file("a", "pub fn broken() {"),
        file("b", "pub fn ok() {}\npub fn also() {}\n"),
        file("c", "pub fn c() {}\n"),
    ]);
    assert!(doc.ast().is_clean(), "{:?}", doc.ast().errors());
    assert_eq!(
        item_texts(&doc, "b"),
        vec!["pub fn ok() {}", "pub fn also() {}"]
    );
    assert_eq!(item_texts(&doc, "c"), vec!["pub fn c() {}"]);
    let ast = doc.ast();
    let ItemRef::Fn(open) = ast.root().items(ast)[0] else {
        panic!("`a`'s item is the open fn")
    };
    assert!(ast.is_incomplete(open.any()), "the open item says so");
    assert_eq!(doc.broken_files().collect::<Vec<_>>(), Vec::<&str>::new());
}

#[test]
fn recovery_ends_at_the_file_boundary() {
    // a real error inside `a`'s open body: recovery resyncs INSIDE `a`
    // and never reads a byte of `b` — every diag is `a`'s, and they are
    // exactly the one-file parse's
    let a = "pub fn broken() { let = ;";
    let doc = parse(vec![
        file("a", a),
        file("b", "pub fn ok() {}\npub fn also() {}\n"),
    ]);
    let alone = Doc::parse(a.to_string(), &mut Interner::new());
    assert_eq!(
        doc.ast().errors(),
        alone.ast().errors(),
        "a's diags are a's alone"
    );
    assert_eq!(doc.broken_files().collect::<Vec<_>>(), vec!["a"]);
    assert_eq!(
        item_texts(&doc, "b"),
        vec!["pub fn ok() {}", "pub fn also() {}"]
    );
}

#[test]
fn a_leading_bom_is_a_document_marker_in_every_file() {
    let doc = parse(vec![
        file("a", "fn a() {}\n"),
        file("b", "\u{FEFF}pub fn b() {}\n"),
    ]);
    assert!(doc.ast().is_clean(), "{:?}", doc.ast().errors());
    assert_eq!(item_texts(&doc, "b"), vec!["pub fn b() {}"]);
}

#[test]
fn a_dangling_doc_comment_attaches_to_nothing_across_the_seam() {
    // `a` ends with a doc comment no decl follows IN THAT FILE; the
    // next file's first decl must not inherit it
    let doc = parse(vec![
        file("a", "fn a() {}\n/// dangling\n"),
        file("b", "pub fn b() {}\n"),
    ]);
    assert!(doc.ast().is_clean());
    let ast = doc.ast();
    let ItemRef::Fn(h) = ast.root().items(ast)[1] else {
        panic!("the second item is `b`'s fn")
    };
    let f = h.get(ast);
    assert!(f.doc.is_empty(), "no doc crosses a file boundary");
}

#[test]
fn lines_number_across_files() {
    let a = "fn a() {\n}\n";
    let b = "fn b() {}\nfn bb() {}\n";
    let doc = parse(vec![file("a", a), file("b", b)]);
    let (sa, sb) = (doc.file_span("a").unwrap(), doc.file_span("b").unwrap());
    // `a` has three line starts (the trailing newline opens an empty
    // last line) — `b`'s first line is doc line 3
    assert_eq!(doc.line_of(sb.lo), 3);
    assert_eq!(doc.line_of(sa.lo), 0);
    for (text, s) in [(a, sa), (b, sb)] {
        for (i, _) in text.char_indices() {
            let byte = s.lo + i as u32;
            let line = doc.line_span(doc.line_of(byte));
            assert!(
                line.lo <= byte && byte <= line.hi,
                "line {line:?} holds byte {byte}"
            );
        }
    }
    // `a`'s last (empty) line ends at `a`'s own end — never over the seam
    assert_eq!(doc.line_span(2), Span::new(sa.hi, sa.hi));
}

#[test]
fn a_crlf_file_does_not_shift_the_next_file() {
    // two CRLF pairs shrink by two bytes under normalization — the next
    // file's base is the NORMALIZED length + the seam
    let doc = parse(vec![
        file("a", "fn a() {}\r\nfn c() {}\r\n"),
        file("b", "pub fn b() {}\n"),
    ]);
    assert_eq!(doc.file_span("a").unwrap(), Span::new(0, 20));
    assert_eq!(doc.file_span("b").unwrap(), Span::new(21, 35));
    assert_eq!(item_texts(&doc, "b"), vec!["pub fn b() {}"]);
}

#[test]
fn files_lists_every_key_in_address_order() {
    let doc = parse(vec![
        file("", "fn a() {}\n"),
        file("b", "fn b() {}\n"),
        file("c/d", "fn d() {}\n"),
    ]);
    assert_eq!(doc.files().collect::<Vec<_>>(), vec!["", "b", "c/d"]);
    assert_eq!(doc.broken_files().collect::<Vec<_>>(), Vec::<&str>::new());
    assert!(doc.file_span("nope").is_none());
}

#[test]
fn broken_files_names_each_dirty_file_once() {
    let doc = parse(vec![
        file("a", "pub const"),
        file("b", "fn ok() {}"),
        file("c", "}}}"),
        file("d", "fn fine() {}"),
    ]);
    let broken = doc.broken_files().collect::<Vec<_>>();
    assert_eq!(broken, vec!["a", "c"]);
    assert_eq!(item_texts(&doc, "d"), vec!["fn fine() {}"]);
}

#[test]
#[should_panic(expected = "a multi-file doc is a cold artifact")]
fn editing_a_multi_file_doc_refuses() {
    let mut doc = parse(vec![file("a", "fn a() {}\n"), file("b", "fn b() {}\n")]);
    doc.edit(
        Edit {
            start: 0,
            old_end: 0,
            text: "x".to_string(),
        },
        &mut Interner::new(),
    );
}
