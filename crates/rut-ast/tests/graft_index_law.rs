//! The comment-chain lookup and one-pass-lookahead laws (L3, L5).
//!
//! The lexer's comment table holds every comment row with attachment
//! metadata; `doc_above` binary searches the attachable `//` rows and
//! walks only the attached chain (≡ the linear reference walk), and
//! `closes_at_own_level_ahead` is the parser's one on-demand forward brace
//! scan from the cursor (≡ the reference forward scan on balanced,
//! unbalanced, nested and EOF inputs), spent only when a declaration head
//! appears inside a body — no precomputed recovery table.

mod common;

use common::parse;

use rut_ast::lexer::token::{Comment, Tok, Token};
use rut_ast::{CommentData, Doc, Interner, ItemRef};

fn tokens_of(src: &str) -> Vec<Token> {
    let (out, _) = common::lex(src);
    out.toks
}

fn between<'a>(src: &'a str, start: &str, end: &str) -> &'a str {
    let at = src
        .find(start)
        .unwrap_or_else(|| panic!("missing {start:?}"));
    let rest = &src[at..];
    let stop = rest
        .find(end)
        .unwrap_or_else(|| panic!("missing {end:?} after {start:?}"));
    &rest[..stop]
}

fn line_initial(src: &str, lo: usize) -> bool {
    let line_start = src[..lo].rfind(['\n', '\r']).map(|i| i + 1).unwrap_or(0);
    let prefix_start = if line_start == 0 && matches!(src.as_bytes(), [0xEF, 0xBB, 0xBF, ..]) {
        3
    } else {
        line_start
    };
    src.as_bytes()[prefix_start..lo]
        .iter()
        .all(|&b| b == b' ' || b == b'\t')
}

fn next_code_and_nl(src: &str, hi: usize) -> (u32, u32) {
    let bytes = src.as_bytes();
    let mut at = hi;
    while at < bytes.len() && matches!(bytes[at], b' ' | b'\t' | b'\n' | b'\r') {
        at += 1;
    }
    if at == bytes.len() {
        return (u32::MAX, 0);
    }
    let mut nl = 0u32;
    let mut i = hi;
    while i < at {
        if bytes[i] == b'\r' {
            i += if i + 1 < at && bytes[i + 1] == b'\n' {
                2
            } else {
                1
            };
            nl += 1;
        } else if bytes[i] == b'\n' {
            i += 1;
            nl += 1;
        } else {
            i += 1;
        }
    }
    (at as u32, nl)
}

/// The pre-index reference: a reverse linear walk over ALL comment rows
/// applying the attachment rules directly.
fn reference_doc_chain(src: &str, comments: &[Comment], lo: u32) -> Vec<CommentData> {
    let mut out = Vec::new();
    let mut bound = lo;
    let mut first = true;
    while let Some(c) = comments.iter().rev().find(|c| {
        c.span.hi <= bound
            && src[c.span.lo as usize..].starts_with("//")
            && line_initial(src, c.span.lo as usize)
    }) {
        let (next_code, nl_after) = next_code_and_nl(src, c.span.hi as usize);
        let attaches = next_code == bound && (first || nl_after <= 1);
        if !attaches {
            break;
        }
        out.push(CommentData { span: c.span });
        bound = c.span.lo;
        first = false;
    }
    out.reverse();
    out
}

#[test]
fn graft_index_law_is_the_table_lookup_and_the_lookahead_is_on_demand() {
    let read = |rel: &str| {
        std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(rel))
            .unwrap_or_else(|e| panic!("{rel}: {e}"))
    };
    let mod_rs = read("src/parser/mod.rs");
    let stmt_rs = read("src/parser/frame/block.rs");
    let lexer_lexeme_rs = read("src/lexer/lexeme.rs");
    let token_rs = read("src/lexer/token.rs");

    // The parser owns no comment scanning: no Graft/graft_table and no
    // second row type; its one table is the lexer's `Comment` table.
    assert!(!mod_rs.contains("struct Graft"));
    assert!(!mod_rs.contains("fn graft_table"));
    assert!(!token_rs.contains("struct CommentRow"));
    assert!(mod_rs.contains("comments: &'a [Comment]"));
    // the entry is the constructor and the verb — no free entry
    // function, no store swap, no throwaway root
    for forbidden in ["parse_item_window(", "fn parse_tree(", "mem::replace(ast"] {
        assert!(
            !mod_rs.contains(forbidden),
            "parser/mod.rs must not contain `{forbidden}`"
        );
    }
    let comment_struct = between(&token_rs, "pub struct Comment {", "\n}\n");
    for field in ["span:", "next_code:", "nl_after:", "attachable:"] {
        assert!(comment_struct.contains(field), "Comment misses `{field}`");
    }
    assert!(
        !comment_struct.contains("doc:"),
        "Comment carries no doc flag"
    );

    // The lexer records attachment metadata in the one comment table
    // while scanning the raw text.
    assert!(
        lexer_lexeme_rs.contains("fn note_comment("),
        "the lexer owns comment attachment metadata"
    );
    assert!(
        lexer_lexeme_rs.contains("attachable"),
        "the lexer marks attachable line comments"
    );
    assert!(
        lexer_lexeme_rs.contains("count_line_breaks("),
        "nl_after uses the shared raw line-break count"
    );

    // doc_above binary searches and walks only the attached chain.
    let doc_above = between(
        &mod_rs,
        "pub(crate) fn doc_above",
        "\n    // ---- the entry verb: fences, driver, root, panel ----",
    );
    assert!(
        doc_above.contains("partition_point"),
        "doc_above must binary search the sorted rows"
    );
    assert!(
        !doc_above.contains(".iter()") && !doc_above.contains(".rev()"),
        "doc_above must not scan the table: {doc_above}"
    );

    // Best-effort recovery pays its own way: no precomputed close-ahead
    // table in the constructor or the parser; one on-demand forward scan
    // gate on `Parser`, asked by the block guard.
    let ctor = between(&mod_rs, "pub(crate) fn new(", "\n    }\n");
    assert!(
        !ctor.contains("close_ahead"),
        "Parser::new must not build a close-ahead table: {ctor}"
    );
    for gone in ["close_ahead_table", "close_ahead_at", "close_ahead:"] {
        assert!(
            !mod_rs.contains(gone),
            "parser/mod.rs must not contain `{gone}`"
        );
    }
    let scan = between(
        &mod_rs,
        "pub(crate) fn closes_at_own_level_ahead(&self) -> bool",
        "\n    }\n",
    );
    for expected in [
        "Tok::LBrace",
        "Tok::RBrace",
        "Tok::Eof",
        "self.cursor.pos()",
    ] {
        assert!(
            scan.contains(expected),
            "closes_at_own_level_ahead must contain `{expected}`: {scan}"
        );
    }
    assert!(
        !scan.contains(".rev()"),
        "closes_at_own_level_ahead must be a forward scan: {scan}"
    );

    // The block guard asks the Parser gate directly — no forwarder and no
    // raw window scan in frame/block.rs.
    let guard = between(&stmt_rs, "let decl_head = ", ";\n");
    assert!(
        guard.contains("p.closes_at_own_level_ahead()"),
        "the guard must ask the Parser gate: {guard}"
    );
    assert!(
        !stmt_rs.contains("fn closes_at_own_level_ahead")
            && !stmt_rs.contains("for t in")
            && !stmt_rs.contains("p.toks"),
        "frame/block.rs must not carry a forwarder or scan tokens"
    );
    assert!(
        !stmt_rs.contains("for t in &p.toks")
            && !stmt_rs.contains("for t in p.remaining_tokens()")
            && !stmt_rs.contains("for t in p.toks"),
        "frame/block.rs must contain no forward brace scan"
    );
}

#[test]
fn doc_chains_match_the_reference_linear_walk() {
    // Explicit expectations for the reference itself, so a broken
    // reference cannot silently agree with a broken parser.
    let proof = "/// one\n/// two\nconst target = 1;\n";
    let (out, _) = common::lex(proof);
    let comments = out.comments;
    let target_lo = proof.find("const target").unwrap() as u32;
    assert_eq!(
        reference_doc_chain(proof, &comments, target_lo)
            .iter()
            .map(|c| proof[c.span.lo as usize..c.span.hi as usize].to_string())
            .collect::<Vec<_>>(),
        ["/// one", "/// two"]
    );

    let prefixes = [
        "",
        "/// one\n",
        "// plain\n",
        "/// one\n/// two\n",
        "/// one\n/// two\n/// three\n",
        "/// one\n\n/// two\n",
        "/// one\n\n\n/// two\n",
        "/// one\n/// two\n\n",
        "/// one\n/// two\n\n\n",
        "/* block */\n",
        "/** doc block */\n",
        "/// one\n/* gap */\n",
        "const pad = 0;\n",
        "const pad = 0; // trailing\n",
        "const pad = 0; // trailing\n/// one\n",
        "const pad = 0;\n/// one\n",
        "/// one\n/// two\nconst pad = 0;\n",
        "const pad = 0;\n/// one\n/// two\n",
        "/** block doc */\n/// line\n",
        "  /// indented\n",
        "const pad = 0;\n\n/// one\n/// two\n",
    ];
    let suffixes = ["", "/// eof\n", "// trailing eof"];
    for prefix in prefixes {
        for suffix in suffixes {
            let src = format!("{prefix}const target = 1;\n{suffix}");
            let (out, _) = common::lex(&src);
            let comments = out.comments;
            let doc = Doc::parse(src.clone(), &mut Interner::new());
            assert!(
                doc.ast().errors().is_empty(),
                "generated case must parse clean: {src:?}: {:?}",
                doc.ast().errors()
            );
            let ast = doc.ast();
            let items = ast.root().items(ast);
            let mut seen_const = 0;
            for item in items {
                let ItemRef::ModuleConst(h) = *item else {
                    panic!("only module consts expected in {src:?}");
                };
                let node = h.get(ast);
                assert_eq!(
                    node.doc.0,
                    reference_doc_chain(&src, &comments, node.span.lo),
                    "doc chain ≡ reference linear walk: {src:?}"
                );
                seen_const += 1;
            }
            assert!(seen_const >= 1, "at least the target const parses: {src:?}");
        }
    }

    // Attachment facts directly through the public tree.
    let src = "/// first\n/// second\nconst a = 1;\n";
    let doc = Doc::parse(src.to_string(), &mut Interner::new());
    let ast = doc.ast();
    let ItemRef::ModuleConst(h) = ast.root().items(ast)[0] else {
        panic!("const expected");
    };
    assert_eq!(
        h.get(ast)
            .doc
            .lines(doc.text(doc.span()))
            .collect::<Vec<_>>(),
        ["/ first", "/ second"]
    );
    let src = "/// one\n/* block */\nconst a = 1;\n";
    let doc = Doc::parse(src.to_string(), &mut Interner::new());
    let ast = doc.ast();
    let ItemRef::ModuleConst(h) = ast.root().items(ast)[0] else {
        panic!("const expected");
    };
    assert!(
        h.get(ast).doc.is_empty(),
        "a block comment breaks the chain"
    );
}

fn reference_closes_at_own_level_ahead(toks: &[Token], pos: usize) -> bool {
    let mut depth = 0i32;
    for t in &toks[pos..] {
        match t.tok {
            Tok::LBrace => depth += 1,
            Tok::RBrace => {
                if depth == 0 {
                    return true;
                }
                depth -= 1;
            }
            Tok::Eof => break,
            _ => {}
        }
    }
    false
}

fn observe_close_ahead_decision(src: &str) -> bool {
    let (doc, diags) = parse(src);
    let ast = doc.ast();
    let items = ast.root().items(ast);
    let refused = diags
        .iter()
        .any(|d| d.message.contains("cannot appear inside a body"));
    let unclosed = diags.iter().any(|d| d.message.contains("unclosed `{`"));
    if refused && !unclosed {
        assert_eq!(
            items.len(),
            1,
            "a balanced body keeps its declaration inside: {diags:?}"
        );
        true
    } else if unclosed && !refused {
        assert_eq!(
            items.len(),
            2,
            "an unclosed body hands the declaration to the module: {diags:?}"
        );
        false
    } else {
        panic!("unexpected parse outcome for {src:?}: items={items:?}, diags={diags:?}");
    }
}

#[test]
fn closes_at_own_level_ahead_matches_the_reference_scan() {
    let snippets = [
        ("function inner() -> nil { return; }", "function inner"),
        (
            "function inner() -> nil { if (true) { return; } }",
            "function inner",
        ),
        (
            "function inner() -> nil { let s = \"}\"; }",
            "function inner",
        ),
        (
            "function inner() -> nil { /* } */ return; }",
            "function inner",
        ),
        ("struct Inner { x: int32; }", "struct Inner"),
    ];
    let tails = [("\n}\n", "balanced"), ("\n", "unclosed")];
    for (snippet, needle) in snippets {
        for (tail, label) in tails {
            let src = format!("function outer() -> nil {{\n    {snippet}{tail}");
            let toks = tokens_of(&src);
            let inner_lo = src.find(needle).unwrap() as u32;
            let idx = toks
                .iter()
                .position(|t| t.span.lo == inner_lo)
                .expect("the inner declaration head token");
            let expected = reference_closes_at_own_level_ahead(&toks, idx);
            let observed = observe_close_ahead_decision(&src);
            assert_eq!(
                observed, expected,
                "{label}: `{snippet}` ref={expected} src={src:?}"
            );
        }
    }

    // Unbalanced/nested snippet shapes: the closer count across nested
    // braces decides the reference exactly as the table does.
    let nested_cases = [
        (
            "function inner() -> nil { if (true) { }",
            "\n}\n}\n",
            true,
            "nested open plus two closers has a closer at own level",
        ),
        (
            "function inner() -> nil { if (true) { }",
            "\n}\n",
            false,
            "nested open plus one closer is still unclosed",
        ),
        (
            "function inner() -> nil { let s = \"}\";",
            "\n}\n}\n",
            true,
            "a brace inside a string does not close anything",
        ),
        (
            "function inner() -> nil { let s = \"}\";",
            "\n}\n",
            false,
            "a string brace alone cannot close the outer body",
        ),
        (
            "function inner() -> nil { /* } */ return;",
            "\n}\n}\n",
            true,
            "a brace inside a comment does not close anything",
        ),
        (
            "function inner() -> nil { /* } */ return;",
            "\n}\n",
            false,
            "a comment brace alone cannot close the outer body",
        ),
    ];
    for (snippet, tail, want, why) in nested_cases {
        let src = format!("function outer() -> nil {{\n    {snippet}{tail}");
        let toks = tokens_of(&src);
        let inner_lo = src.find("function inner").unwrap() as u32;
        let idx = toks
            .iter()
            .position(|t| t.span.lo == inner_lo)
            .expect("the inner declaration head token");
        let expected = reference_closes_at_own_level_ahead(&toks, idx);
        assert_eq!(expected, want, "{why}: reference scan");
        let observed = observe_close_ahead_decision(&src);
        assert_eq!(observed, expected, "{why}: parser table: {src:?}");
    }

    // Empty/EOF at the query position answers false in the reference.
    let toks = tokens_of("");
    let eof = toks.iter().position(|t| matches!(t.tok, Tok::Eof)).unwrap();
    assert!(!reference_closes_at_own_level_ahead(&toks, eof));
    assert_eq!(parse("").1.len(), 0, "an empty document is clean");
}

#[test]
fn parse_corpus_stays_clean() {
    let roots = [
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples"),
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../demo/src/examples"),
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../pkgs"),
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../crates/rut-driver/builtin"),
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../benches/workloads"),
    ];
    let mut files = Vec::new();
    let mut stack = roots.to_vec();
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for e in entries.flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else if p.extension().map(|x| x == "rut").unwrap_or(false) {
                files.push(p);
            }
        }
    }
    files.sort();
    assert!(!files.is_empty(), "the corpus roots must exist");
    let mut failures = Vec::new();
    for path in &files {
        let Ok(src) = std::fs::read_to_string(path) else {
            continue;
        };
        let doc = Doc::parse(src, &mut Interner::new());
        if let Some(first) = doc.ast().errors().first() {
            failures.push(format!(
                "{}:{}: {}",
                path.display(),
                first.span.lo,
                first.message
            ));
        }
    }
    assert!(
        failures.is_empty(),
        "{} corpus file(s) failed:\n{}",
        failures.len(),
        failures.join("\n")
    );
}
