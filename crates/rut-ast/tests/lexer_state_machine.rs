//! The token/unit-driven lexer machine — deeply nested invalid input is
//! bounded without recursive helpers or host stack growth, interpolation
//! context lexes ordinary tokens, level-0/level-1 newline/comment
//! transitions loop cleanly, and a quote or error inside an
//! interpolation unwinds the passive frame stack back to Root normal
//! mode (Root always sits at the stack bottom).

mod common;

use rut_ast::lexer::span::Span;
use rut_ast::lexer::token::{FPart, Tok, Token};
use rut_ast::Doc;
use rut_ast::Interner;

fn on_small_stack<F: FnOnce() + Send + 'static>(f: F) {
    let child = std::thread::Builder::new()
        .stack_size(96 * 1024)
        .spawn(f)
        .expect("spawn");
    child
        .join()
        .expect("the state machine must not overflow the host stack");
}

fn one_fstr(
    src: &str,
) -> (
    rut_ast::lexer::token::FormattedStringTok,
    Vec<rut_ast::lexer::diag::Diag>,
) {
    let (out, budget) = common::lex(src);
    let toks = out.toks;
    let diags = budget.rows();
    let mut fs: Vec<rut_ast::lexer::token::FormattedStringTok> = toks
        .iter()
        .filter_map(|t| match &t.tok {
            Tok::FormattedString(f) => Some(f.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(
        fs.len(),
        1,
        "{src:?}: expected one format literal: {toks:?}"
    );
    (fs.remove(0), diags.to_vec())
}

#[test]
fn deep_invalid_openers_are_bounded_on_a_small_stack() {
    on_small_stack(|| {
        let src = "f\"{".repeat(5000);
        // Depth is the parser's one authority: the lexer emits no
        // `nesting too deep` row and stays iterative over the deep opener
        // run. Under plan B each closed format token is followed by a
        // root `{`; the whole run stays linear with no lexer rows.
        let (out, budget) = common::lex(&src);
        let toks = out.toks;
        let diags = budget.rows();
        assert!(diags.is_empty(), "exact lexer panel: {diags:?}");
        assert_eq!(toks.len(), 5001, "2500 format+brace pairs + EOF");
        assert_eq!(toks[0].span, Span::new(0, 5));
        assert!(matches!(
            &toks[0].tok,
            Tok::FormattedString(f)
                if matches!(
                    f.parts.as_slice(),
                    [FPart::Interpolation(it)]
                        if (it.span.lo, it.span.hi) == (2, 4)
                            && matches!(
                                it.tokens.as_slice(),
                                [Token { tok: Tok::Ident, span }]
                                    if &src[span.lo as usize..span.hi as usize] == "f"
                            )
                )
        ));
        assert_eq!(toks[1].tok, Tok::LBrace);
        assert_eq!(toks[1].span, Span::new(5, 6));
        assert!(matches!(toks.last().map(|t| &t.tok), Some(Tok::Eof)));
        assert_eq!(toks.last().unwrap().span, Span::new(15000, 15000));

        // the parser consumes the same token stream boundedly and does
        // not cascade past its per-file diagnostic budget.
        let doc = Doc::parse(src.clone(), &mut Interner::new());
        let errors = doc.ast().errors();
        assert_eq!(
            errors[0].message,
            "expected a declaration, found format string"
        );
        assert_eq!(errors[0].span, Span::new(0, 5));
        assert!(errors.len() < 64, "bounded parser panel: {errors:?}");
        assert!(errors.iter().all(|d| d.message != "nesting too deep"));
    });
}

#[test]
fn deep_interpolation_tokens_stay_plain_on_a_small_stack() {
    on_small_stack(|| {
        let inner = "f r x ".repeat(1000);
        let src = format!("f\"{{{inner}}}\"");
        let (f, diags) = one_fstr(&src);
        assert!(
            diags.is_empty(),
            "ordinary tokens, no lexer rows: {diags:?}"
        );
        let interp = f
            .parts
            .iter()
            .find_map(|p| match p {
                FPart::Interpolation(it) => Some(it),
                FPart::Lit(_) => None,
            })
            .expect("one interpolation");
        assert_eq!(interp.tokens.len(), 3000, "1000 * (f, r, x)");
        assert!(
            interp.tokens.iter().all(|t| t.tok == Tok::Ident),
            "only ordinary identifiers inside the interpolation: {:?}",
            interp.tokens
        );
        assert!(
            interp.tokens.iter().all(|t| !matches!(
                t.tok,
                Tok::Str(_) | Tok::RawStr(_) | Tok::FormattedString(_)
            )),
            "plan B never tokenizes a nested literal in an interpolation"
        );
        assert_eq!(
            &src[interp.tokens[0].span.lo as usize..interp.tokens[0].span.hi as usize],
            "f"
        );
        assert_eq!(
            &src[interp.tokens[1].span.lo as usize..interp.tokens[1].span.hi as usize],
            "r"
        );

        // the parser refuses the second token once and keeps the rest of
        // the statement clean
        let wrapped = format!("function f() -> nil {{\n    let s = {src};\n    let after = 1;\n}}");
        let doc = Doc::parse(wrapped, &mut Interner::new());
        assert!(
            doc.ast().errors().len() == 1,
            "one parser row: {:?}",
            doc.ast().errors()
        );
        assert_eq!(
            doc.ast().errors()[0].message,
            "an interpolation holds one reference — write {name}"
        );
    });
}

#[test]
fn level_transitions_loop_bounded() {
    // 2000 valid level >= 1 format literals with multiline comments in
    // their interpolations
    let mut src = String::from("function f() -> nil {\n");
    for i in 0..2000 {
        src.push_str(&format!("    let s{i} = f#\"a {{x /* c\ni */}} b\"#;\n"));
    }
    src.push_str("}\n");
    let (_, budget) = common::lex(&src);
    let diags = budget.rows();
    assert!(diags.is_empty(), "level-1 transitions clean: {diags:?}");

    // 1000 level-0 literals each crossing a newline inside an
    // interpolation: each unwinds to the root normal mode and the next line starts
    // a fresh format literal
    let mut bad = String::new();
    for _ in 0..1000 {
        bad.push_str("f\"a {x\n");
    }
    let (_, budget) = common::lex(&bad);
    let diags = budget.rows();
    assert!(!diags.is_empty());
    assert!(
        diags
            .iter()
            .all(|d| d.message == "unterminated format string"),
        "every row is the owning literal's unterminated row: {diags:?}"
    );
    assert!(
        diags.len() < 64,
        "the diagnostic panel is bounded: {}",
        diags.len()
    );
}

#[test]
fn nested_frames_unwind_to_root_after_a_level0_newline() {
    // a comment inside a level-0 interpolation crosses a newline: the
    // partial block-comment row is emitted first, then the unterminated
    // format-string row at the outer opener, and the comment table keeps
    // the consumed partial comment. The next line lexes in root normal
    // mode (`y` then `}`).
    let src = "f\"a {x /* c\ny}";
    let (out, budget) = common::lex(src);
    let toks = out.toks;
    let diags = budget.rows();
    assert_eq!(diags.len(), 2, "two rows: {diags:?}");
    assert_eq!(diags[0].message, "unterminated block comment");
    assert_eq!(
        (diags[0].span.lo, diags[0].span.hi),
        (7, 11),
        "the partial comment spans `/* c`"
    );
    assert_eq!(diags[1].message, "unterminated format string");
    assert_eq!(diags[1].span.lo, 0);
    assert_eq!(out.comments.len(), 1, "partial comment row recorded");
    assert_eq!(
        &src[out.comments[0].span.lo as usize..out.comments[0].span.hi as usize],
        "/* c"
    );
    assert_eq!(out.comments[0].text(src), " c");
    assert!(
        toks.iter().any(|t| t.span.lo >= 11
            && t.tok == Tok::Ident
            && &src[t.span.lo as usize..t.span.hi as usize] == "y"),
        "the next line lexes normally: {toks:?}"
    );
    assert!(
        toks.iter().any(|t| t.span.lo >= 11 && t.tok == Tok::RBrace),
        "the closing brace lexes in root normal mode: {toks:?}"
    );
}

#[test]
fn unterminated_interpolation_at_eof_closes_for_the_parser() {
    // a missing `}` at EOF closes the interpolation token window without
    // a lexer row; the parser owns the `expected '}'` row
    let src = "f#\"a {x /* c\nd */";
    let (f, diags) = one_fstr(src);
    assert_eq!(diags.len(), 1, "one unterminated literal row: {diags:?}");
    assert_eq!(diags[0].message, "unterminated format string");
    assert_eq!(diags[0].span.lo, 0);
    let interp = f
        .parts
        .iter()
        .find_map(|p| match p {
            FPart::Interpolation(it) => Some(it),
            FPart::Lit(_) => None,
        })
        .expect("an interpolation token window");
    assert!(
        interp
            .tokens
            .iter()
            .any(|t| t.tok == Tok::Ident && &src[t.span.lo as usize..t.span.hi as usize] == "x"),
        "{:?}",
        interp.tokens
    );
    assert!(
        interp.tokens.iter().all(|t| t.tok != Tok::Eof),
        "no synthetic EOF"
    );
}

#[test]
fn frame_units_are_state_only_without_scans() {
    let files = [
        (
            "interpolation.rs",
            include_str!("../src/lexer/interpolation.rs"),
        ),
        ("mod.rs", include_str!("../src/lexer/mod.rs")),
        ("frames.rs", include_str!("../src/lexer/frames.rs")),
        ("root.rs", include_str!("../src/lexer/root.rs")),
        ("lexeme.rs", include_str!("../src/lexer/lexeme.rs")),
        ("literal.rs", include_str!("../src/lexer/literal.rs")),
        ("ops.rs", include_str!("../src/lexer/ops.rs")),
        ("cursor.rs", include_str!("../src/lexer/cursor.rs")),
    ];
    for (name, src) in files {
        for needle in [
            "literal_owner",
            "interp_parent_owner",
            "frame_hash",
            "FrameId",
            "Owner",
            "next_frame_id",
            "alloc_frame_id",
            "push_root_frame",
            "check_child_frame",
            "SelfLiteral",
            "Enclosing",
            "fn step(",
            ".step(",
        ] {
            assert!(!src.contains(needle), "{name} keeps no `{needle}` remnant");
        }
    }
    let mod_rs = include_str!("../src/lexer/mod.rs");
    let literal_rs = include_str!("../src/lexer/literal.rs");
    let frames_rs = include_str!("../src/lexer/frames.rs");
    for (name, src) in files {
        for needle in [
            "emit_child",
            "push_code_token",
            "terminate_literal",
            "terminate_enclosing_at",
        ] {
            assert!(!src.contains(needle), "{name} keeps no `{needle}` remnant");
        }
    }
    assert!(
        !literal_rs.contains("impl LiteralState"),
        "literal state is plain data; scanning lives on Lexer"
    );
    assert!(
        !frames_rs.contains("impl LexFrame"),
        "frames are plain state"
    );
    assert!(literal_rs.contains("enum LiteralKind"));
    assert!(literal_rs.contains("struct LiteralState"));
    assert_eq!(
        literal_rs.matches("fn scan_literal_header(").count(),
        1,
        "one header rule owns quote and r/f prefixes"
    );
    assert!(
        !literal_rs.contains("prefixed_after_word"),
        "prefix recognition lives only in the header rule"
    );
    assert!(mod_rs.contains("fn has_hashes_at("));
    assert!(
        !mod_rs.contains("hash_run_at"),
        "delimiter checks are bounded, never an unbounded hash run scan"
    );
    assert!(
        !include_str!("../src/lexer/interpolation.rs").contains("quote"),
        "plan B: interpolation has no quote heuristic"
    );
    assert!(mod_rs.contains("vec![LexFrame::Root(RootCtx::new())]"));
    assert!(
        !mod_rs.contains("fn drive_frames"),
        "the one driver loop lives in run(), not a second frame driver"
    );
    assert!(
        !mod_rs.contains("insert(0"),
        "Root gets no insert(0) special placement in the driver"
    );
    assert!(
        !mod_rs.contains("root_stepping"),
        "Root gets no implicit-parent stepping state"
    );
    for (name, src) in files {
        assert!(
            !src.contains("scan_until_boundary"),
            "{name} has no frame-owned scanner"
        );
        assert!(
            !src.contains("scan_root("),
            "{name} has no frame scanner family"
        );
        assert!(
            !src.contains("scan_interp("),
            "{name} has no frame scanner family"
        );
        assert!(
            !src.contains("scan_string("),
            "{name} has no frame scanner family"
        );
        assert!(
            !src.contains("scan_raw_string("),
            "{name} has no frame scanner family"
        );
        assert!(
            !src.contains("scan_formatted_string("),
            "{name} has no frame scanner family"
        );
        assert!(
            !src.contains("enum FrameKind"),
            "{name} has no FrameKind enum"
        );
        assert!(!src.contains("enum Act"), "{name} has no Act verdict enum");
        assert!(!src.contains("enum Keep"), "{name} has no Keep enum");
        assert!(
            !src.contains("enum CodeSite"),
            "{name} has no CodeSite enum"
        );
        for lookahead in [
            "plain_string_close",
            "plain_escape_end",
            "interpolation_closes_after",
            "plain_string_closes_at",
        ] {
            assert!(
                !src.contains(lookahead),
                "{name} keeps no unbounded string lookahead `{lookahead}`"
            );
        }
    }
    assert!(mod_rs.contains("while !self.is_eof()"));
    assert!(mod_rs.contains("fn scan_unit("));
    assert!(mod_rs.contains("fn finish_at_eof("));
    assert!(mod_rs.contains("fn audit_tokens(&self)"));
    // the audit rides `run`: after the `Eof` push, before the
    // destructuring return — every lex in this suite runs it in debug.
    let run_body = &mod_rs[mod_rs.find("pub fn run(").expect("run is the one cold lex")..];
    let eof_push = run_body
        .find("tok: Tok::Eof,")
        .expect("run pushes the [len, len] Eof");
    let audit = run_body
        .find("self.audit_tokens()")
        .expect("run audits the token stream it produced");
    let destructure = run_body
        .find("let Lexer {")
        .expect("run destructures to answer its list");
    assert!(
        eof_push < audit && audit < destructure,
        "run audits its list after the Eof push and before the destructuring return"
    );
    let root_rs = include_str!("../src/lexer/root.rs");
    assert!(
        !root_rs.contains("push_frame"),
        "root.rs never pushes frames directly"
    );
    assert_eq!(mod_rs.matches("fn push_frame(").count(), 1);
    assert_eq!(
        mod_rs.matches("self.frames.push(").count(),
        1,
        "push_frame is the one frame push entry"
    );
    for (name, src) in files {
        if name == "mod.rs" {
            continue;
        }
        assert!(
            !src.contains(".frames.push"),
            "{name} pushes frames only through push_frame"
        );
    }
}

#[test]
fn root_frame_anchors_repeated_top_level_literals_and_quote_recovery() {
    let src = "f\"a {r} b\" r#\"y\"# \"z\" // c\n";
    let (out, budget) = common::lex(src);
    let toks = out.toks;
    let diags = budget.rows();
    assert!(diags.is_empty(), "{diags:?}");
    let kinds: Vec<_> = toks.iter().map(|t| &t.tok).collect();
    assert!(
        matches!(
            kinds.as_slice(),
            [
                Tok::FormattedString(_),
                Tok::RawStr(_),
                Tok::Str(_),
                Tok::Eof
            ]
        ),
        "{toks:?}"
    );

    // Plan B quote recovery: the quote closes the interpolation and the
    // level-0 format at the same byte; the following source lexes at
    // root and the next top-level string still pushes/pops at Root.
    let src = "f\"a {\"x\ny} \"z\"";
    let (out, budget) = common::lex(src);
    let toks = out.toks;
    let diags = budget.rows();
    assert!(diags.is_empty(), "{diags:?}");
    assert_eq!(toks[0].span, Span::new(0, 6));
    let Tok::FormattedString(f) = &toks[0].tok else {
        panic!("expected one format literal: {toks:?}");
    };
    assert!(matches!(
        f.parts.as_slice(),
        [FPart::Lit(s), FPart::Interpolation(it)]
            if s == "a " && (it.span.lo, it.span.hi) == (4, 5) && it.tokens.is_empty()
    ));
    assert!(
        toks.iter()
            .any(|t| matches!(&t.tok, Tok::Str(s) if s == "z") && t.span == Span::new(11, 14)),
        "root normal mode resumes after the format close: {toks:?}"
    );
}

#[test]
fn eof_after_level0_interp_and_block_comment_unwinds_in_order() {
    // EOF immediately after an interpolation opener closes the empty
    // window for the parser and emits the owning format row.
    let (out, diags) = common::lex("f\"a {");
    assert_eq!(diags.rows().len(), 1, "{:?}", diags.rows());
    assert_eq!(diags.rows()[0].message, "unterminated format string");
    assert_eq!((diags.rows()[0].span.lo, diags.rows()[0].span.hi), (0, 5));
    let Tok::FormattedString(f) = &out.toks[0].tok else {
        panic!("expected format literal: {:?}", out.toks);
    };
    let [FPart::Lit(s), FPart::Interpolation(interp)] = f.parts.as_slice() else {
        panic!("expected lit + interp: {:?}", f.parts);
    };
    assert_eq!(s, "a ");
    assert_eq!((interp.span.lo, interp.span.hi), (4, 5));
    assert!(interp.tokens.is_empty());
    assert_eq!(out.toks.last().map(|t| &t.tok), Some(&Tok::Eof));

    // EOF after a token in the interpolation closes the window at the
    // last token's end.
    let src = "f\"a {x";
    let (out, diags) = common::lex(src);
    assert_eq!(diags.rows().len(), 1, "{:?}", diags.rows());
    assert_eq!(diags.rows()[0].message, "unterminated format string");
    assert_eq!((diags.rows()[0].span.lo, diags.rows()[0].span.hi), (0, 6));
    assert!(matches!(
        &out.toks[0].tok,
        Tok::FormattedString(f)
            if matches!(
                f.parts.as_slice(),
                [FPart::Lit(s), FPart::Interpolation(it)]
                    if s == "a " && (it.span.lo, it.span.hi) == (4, 6)
                        && matches!(
                            it.tokens.as_slice(),
                            [Token { tok: Tok::Ident, span }]
                                if &src[span.lo as usize..span.hi as usize] == "x"
                                    && (span.lo, span.hi) == (5, 6)
                        )
            )
    ));

    // EOF inside a level-0 interpolation's block comment keeps the
    // partial comment row, reports the comment row before the owning
    // format row, and still closes the interpolation window.
    for (src, comment_span, interp_span) in [
        ("f\"a {x /* c", (7, 11), (4, 6)),
        ("f#\"a {x /* c", (8, 12), (5, 7)),
    ] {
        let (out, diags) = common::lex(src);
        assert_eq!(diags.rows().len(), 2, "{src:?}: {:?}", diags.rows());
        assert_eq!(diags.rows()[0].message, "unterminated block comment");
        assert_eq!(
            (diags.rows()[0].span.lo, diags.rows()[0].span.hi),
            comment_span,
            "{src:?}"
        );
        assert_eq!(diags.rows()[1].message, "unterminated format string");
        assert_eq!(
            (diags.rows()[1].span.lo, diags.rows()[1].span.hi),
            (0, src.len() as u32)
        );
        assert_eq!(out.comments.len(), 1, "{src:?}");
        let c = &out.comments[0];
        assert_eq!((c.span.lo, c.span.hi), comment_span);
        assert_eq!(c.text(src), " c");
        assert_eq!(c.next_code, u32::MAX);
        assert_eq!(c.nl_after, 0);
        assert!(!c.attachable);
        assert!(matches!(
            &out.toks[0].tok,
            Tok::FormattedString(f)
                if matches!(
                    f.parts.as_slice(),
                    [FPart::Lit(s), FPart::Interpolation(it)]
                        if s == "a " && (it.span.lo, it.span.hi) == interp_span
                            && it.tokens.len() == 1
                )
        ));
        assert_eq!(out.toks[0].span.hi, src.len() as u32);
        assert_eq!(out.toks[1].tok, Tok::Eof);
    }
}
