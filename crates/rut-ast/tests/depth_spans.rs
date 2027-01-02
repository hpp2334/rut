//! Depth-diagnostic spans: the one `nesting too deep` row anchors at the
//! actual crossing opener/operator (never an inner leaf or ancestor node),
//! and the parser carries one structural `Depth { n, at }` record.

mod common;

use common::parse;
use rut_ast::lexer::diag::render_diags;
use rut_ast::lexer::span::Span;

fn line_col(src: &str, pos: u32) -> (usize, usize) {
    let before = &src[..pos as usize];
    let line = before.matches('\n').count() + 1;
    let col = before.rsplit('\n').next().unwrap().chars().count() + 1;
    (line, col)
}

fn snippet_caret(out: &str) -> (String, String) {
    let lines: Vec<&str> = out.lines().collect();
    let snippet = lines
        .iter()
        .find(|l| l.contains(" | "))
        .and_then(|l| l.split_once(" | "))
        .map(|(_, s)| s.to_string())
        .unwrap_or_default();
    let caret = lines
        .iter()
        .filter(|l| l.contains(" | "))
        .nth(1)
        .and_then(|l| l.split_once(" | "))
        .map(|(_, s)| s.to_string())
        .unwrap_or_default();
    (snippet, caret)
}

/// Assert exactly one diagnostic with span `[lo, lo + token.len())`,
/// the given message, and a rendered caret over exactly that token.
fn assert_one_depth_at(src: &str, lo: u32, token: &str) {
    let (_, diags) = parse(src);
    assert_eq!(diags.len(), 1, "want exactly one diagnostic: {diags:?}");
    let d = &diags[0];
    assert_eq!(d.message, "nesting too deep");
    assert_eq!(
        d.span,
        Span::new(lo, lo + token.len() as u32),
        "diagnostic must anchor at `{token}` ({} bytes), got {:?}",
        token.len(),
        &src[d.span.lo as usize..d.span.hi as usize]
    );
    let rendered = render_diags(src, &diags);
    let (snippet, caret) = snippet_caret(&rendered);
    assert!(!snippet.is_empty(), "rendered snippet missing:\n{rendered}");
    assert_eq!(
        caret.trim_start(),
        "^".repeat(token.len()),
        "rendered caret must cover `{token}`:\n{rendered}"
    );
    let indent = caret.len() - caret.trim_start().len();
    if !snippet.contains('…') {
        assert_eq!(
            snippet.get(indent..indent + token.len()),
            Some(token),
            "caret aligns under `{token}`:\n{snippet}\n{caret}"
        );
    }
    let _ = line_col(src, lo);
}

/// Inside a function body, the body Block is one extra AST parent, so the
/// 63rd nested opener is the crossing one.
fn in_fn_let(expr: &str) -> String {
    format!("function f() -> nil {{ let x = {expr}; }}\n")
}

fn in_fn_ty(ty: &str) -> String {
    format!("function f() -> nil {{ let x: {ty} = 0; }}\n")
}

fn nested_blocks(keyword: &str, n: usize) -> String {
    let cond = if keyword == "if" { "true" } else { "false" };
    format!(
        "function f() -> nil {{\n{}    let x = 1;\n{}}}\n",
        format!("    {keyword} ({cond}) {{\n").repeat(n),
        "    }\n".repeat(n)
    )
}

fn nth_from_end(src: &str, needle: &str, n: usize) -> u32 {
    let positions: Vec<usize> = src.match_indices(needle).map(|(i, _)| i).collect();
    positions[positions.len() - n] as u32
}

#[test]
fn nested_while_31_is_clean_and_32_anchors_the_32nd_while() {
    let ok = nested_blocks("while", 31);
    let (_, diags) = parse(&ok);
    assert!(diags.is_empty(), "31 nested whiles parse clean: {diags:?}");

    let src = nested_blocks("while", 32);
    let lo = nth_from_end(&src, "while", 1);
    assert_eq!(line_col(&src, lo), (33, 5), "the 32nd while is line 33");
    assert_one_depth_at(&src, lo, "while");
}

#[test]
fn nested_if_31_is_clean_and_32_anchors_the_32nd_if() {
    let ok = nested_blocks("if", 31);
    let (_, diags) = parse(&ok);
    assert!(diags.is_empty(), "31 nested ifs parse clean: {diags:?}");

    let src = nested_blocks("if", 32);
    let lo = nth_from_end(&src, "if", 1);
    assert_eq!(line_col(&src, lo), (33, 5), "the 32nd if is line 33");
    assert_one_depth_at(&src, lo, "if");
}

#[test]
fn nested_expression_openers_anchor_the_crossing_opener() {
    // parentheses: 63 nested groups parse clean; the 64th `(` crosses.
    let ok = format!("const x = {}1{};\n", "(".repeat(63), ")".repeat(63));
    let (_, diags) = parse(&ok);
    assert!(diags.is_empty(), "63 nested parens parse clean: {diags:?}");
    let src = format!("const x = {}1{};\n", "(".repeat(64), ")".repeat(64));
    let lo = src.find("1").unwrap() as u32 - 1; // the 64th `(` is just before `1`
    assert_eq!(&src[lo as usize..lo as usize + 1], "(");
    assert_one_depth_at(&src, lo, "(");

    // arrays: the 64th `[` crosses (not the inner `1`).
    let ok = format!("const x = {}1{};\n", "[".repeat(63), "]".repeat(63));
    let (_, diags) = parse(&ok);
    assert!(diags.is_empty(), "63 nested arrays parse clean: {diags:?}");
    let src = format!("const x = {}1{};\n", "[".repeat(64), "]".repeat(64));
    let lo = src.find("1").unwrap() as u32 - 1;
    assert_eq!(&src[lo as usize..lo as usize + 1], "[");
    assert_one_depth_at(&src, lo, "[");

    // nullable types: the 64th `?` crosses (not the inner `int64`).
    let ok = format!("const x: {}int64 = 0;\n", "?".repeat(63));
    let (_, diags) = parse(&ok);
    assert!(diags.is_empty(), "63 nested `?` parse clean: {diags:?}");
    let src = format!("const x: {}int64 = 0;\n", "?".repeat(64));
    let lo = src.find("int64").unwrap() as u32 - 1;
    assert_eq!(&src[lo as usize..lo as usize + 1], "?");
    assert_one_depth_at(&src, lo, "?");

    // generic arguments: the 64th `Box<` opener `<` crosses.
    let ok = format!(
        "const x: {}int64{} = 0;\n",
        "Box<".repeat(63),
        ">".repeat(63)
    );
    let (_, diags) = parse(&ok);
    assert!(
        diags.is_empty(),
        "63 nested generics parse clean: {diags:?}"
    );
    let src = format!(
        "const x: {}int64{} = 0;\n",
        "Box<".repeat(64),
        ">".repeat(64)
    );
    let lo = src.find("int64").unwrap() as u32 - 1;
    assert_eq!(&src[lo as usize..lo as usize + 1], "<");
    assert_one_depth_at(&src, lo, "<");

    // Inside a function body's extra Block parent, the 63rd nested
    // opener is the crossing one: `(` / `[` / `?` / `Box<`.
    let fn_cases = [
        (
            format!("{}1{}", "(".repeat(63), ")".repeat(63)),
            in_fn_let as fn(&str) -> String,
        ),
        (
            format!("{}1{}", "[".repeat(63), "]".repeat(63)),
            in_fn_let as fn(&str) -> String,
        ),
        (
            format!("{}int64", "?".repeat(63)),
            in_fn_ty as fn(&str) -> String,
        ),
        (
            format!("{}int64{}", "Box<".repeat(63), ">".repeat(63)),
            in_fn_ty as fn(&str) -> String,
        ),
    ];
    for (body, wrap) in fn_cases {
        // The 62-deep form fits; building it by trimming one outer opener.
        let shorter = match body.as_bytes()[0] {
            b'(' => body.replacen('(', "", 1).replacen(')', "", 1),
            b'[' => body.replacen('[', "", 1).replacen(']', "", 1),
            b'?' => body.replacen('?', "", 1),
            _ => {
                // Box<...> — strip the first `Box<` and matching final `>`.
                let rest = body.strip_prefix("Box<").unwrap();
                let rest = rest.strip_suffix('>').unwrap();
                rest.to_string()
            }
        };
        let ok_src = wrap(&shorter);
        let (_, diags) = parse(&ok_src);
        assert!(
            diags.is_empty(),
            "62 nested openers in a fn body parse clean: {diags:?}"
        );
        let src = wrap(&body);
        let token = match body.as_bytes()[0] {
            b'(' => "(",
            b'[' => "[",
            b'?' => "?",
            _ => "<",
        };
        let lo = match token {
            "(" | "[" | "?" => src.find("int64").or_else(|| src.find('1')).unwrap() as u32 - 1,
            _ => src.find("int64").unwrap() as u32 - 1,
        };
        assert_eq!(&src[lo as usize..lo as usize + 1], token);
        assert_one_depth_at(&src, lo, token);
    }
}

#[test]
fn binary_chain_anchors_the_crossing_operator_not_let() {
    // 64 terms (63 `+` operators) in a let initializer: the crossing site
    // is the deepest `+` operator (the leftmost link of the left-deep
    // chain), never the `let` keyword.
    let src = format!(
        "function f() -> nil {{ let x = {}1; }}\n",
        "1 + ".repeat(63)
    );
    let lo = src.find('+').unwrap() as u32;
    assert_eq!(&src[lo as usize..lo as usize + 1], "+");
    assert!(lo != src.find("let").unwrap() as u32, "not the `let` span");
    assert_one_depth_at(&src, lo, "+");

    // 65 terms: still one row at the crossing operator.
    let src65 = format!(
        "function f() -> nil {{ let x = {}1; }}\n",
        "1 + ".repeat(64)
    );
    let lo65 = src65.find('+').unwrap() as u32;
    assert_one_depth_at(&src65, lo65, "+");

    // 65-term expression statement crosses inside the expression at a `+`.
    let stmt = format!("function f() -> nil {{ {}1; }}\n", "1 + ".repeat(64));
    let lo_stmt = stmt.find('+').unwrap() as u32;
    assert_one_depth_at(&stmt, lo_stmt, "+");
}

#[test]
fn fstring_boundary_anchors_the_literal_opener_not_an_interpolation_leaf() {
    // 62 nested parens leave room for the FStrNode parent; the 63rd paren
    // pushes the literal frame past the cap and must anchor at the `f"`.
    let ok = format!(
        "const s = {}f\"{{a}}\"{};\n",
        "(".repeat(62),
        ")".repeat(62)
    );
    let (_, diags) = parse(&ok);
    assert!(
        diags.is_empty(),
        "62 parens + f-string parse clean: {diags:?}"
    );

    let src = format!(
        "const s = {}f\"{{a}}\"{};\n",
        "(".repeat(63),
        ")".repeat(63)
    );
    let lo = src.find("f\"").unwrap() as u32;
    assert_one_depth_at(&src, lo, "f\"{a}\"");
    let (_, diags) = parse(&src);
    let text = &src[diags[0].span.lo as usize..diags[0].span.hi as usize];
    assert!(text.starts_with("f\""), "literal opener anchors: {text:?}");
}

#[test]
fn recovery_with_over_depth_reports_once_at_the_crossing_opener() {
    // A malformed statement repairs through the one recovery transaction,
    // then an over-depth statement reports once at the crossing `(` with
    // no follow-on row and the next statement still parses.
    let src = format!(
        "function f() -> nil {{\n    let bad = ;\n    let x = {}1{};\n    let y = 2;\n}}\n",
        "(".repeat(64),
        ")".repeat(64)
    );
    let (_, diags) = parse(&src);
    assert_eq!(diags.len(), 2, "one fault + one depth row: {diags:?}");
    let depth: Vec<_> = diags
        .iter()
        .filter(|d| d.message == "nesting too deep")
        .collect();
    assert_eq!(depth.len(), 1, "one depth row: {diags:?}");
    let d = depth[0];
    // The parser's structural metric counts the function body Block:
    // the 63rd nested `(` is the crossing opener (the `f(` in the
    // header is not an AST parent). One 64-open run has two `(` after
    // the crossing point, `f(` included.
    let opens: Vec<usize> = src.match_indices('(').map(|(i, _)| i).collect();
    let lo = opens[opens.len() - 2] as u32;
    assert_eq!(&src[lo as usize..lo as usize + 1], "(");
    assert_eq!(d.span, Span::new(lo, lo + 1), "crossing `(` span");
    assert!(
        diags
            .iter()
            .any(|d| d.message.contains("expected an expression")),
        "the earlier statement's specific row stays: {diags:?}"
    );
    assert!(
        !diags.iter().any(|d| d.message.contains("expected `;`")),
        "no recovery cascade after the depth fence: {diags:?}"
    );

    // The over-depth fence itself is one row at the crossing opener.
    let deep = format!(
        "function f() -> nil {{ let x = {}1{}; let y = 2; }}\n",
        "(".repeat(64),
        ")".repeat(64)
    );
    let opens: Vec<usize> = deep.match_indices('(').map(|(i, _)| i).collect();
    let lo = opens[opens.len() - 2] as u32;
    assert_one_depth_at(&deep, lo, "(");
}

fn parser_source(name: &str) -> String {
    let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("src/parser")
        .join(name);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()))
}

#[test]
fn parser_keeps_one_depth_record_and_no_side_channels() {
    let frame = parser_source("frame/mod.rs");
    let module = parser_source("mod.rs");
    let stmt = parser_source("frame/stmt.rs");
    let expr = parser_source("frame/expr.rs");
    let ty = parser_source("frame/type_.rs");
    let all = [&frame, &module, &stmt, &expr, &ty]
        .into_iter()
        .cloned()
        .collect::<Vec<_>>()
        .join("\n");
    for gone in [
        "child_depth",
        "last_expr_depth",
        "last_block_depth",
        "last_ty_depth",
        "last_pat_depth",
        "max_depth",
        "body_depth",
        "switch_to_hole",
        "restore_from_hole",
    ] {
        assert!(!all.contains(gone), "retired depth side channel `{gone}`");
    }
    assert!(frame.contains("pub(crate) struct Depth {"));
    assert!(frame.contains("pub(crate) n: u32"));
    assert!(frame.contains("pub(crate) at: Span"));
    // the one `>` budget comparison lives in the sealed depth budget:
    // `drive` admits and releases charges there and no frame file
    // spells the cap or the account's arithmetic
    let budget = parser_source("depth_budget.rs");
    assert!(budget.contains("fn over(total: u32) -> bool"));
    assert!(budget.contains("pub(super) struct DepthBudget {"));
    for src in [&module, &stmt, &expr, &ty] {
        assert!(
            !src.contains("MAX_DEPTH - ") && !src.contains("depth_total"),
            "no hand arithmetic over the budget: {src:?}"
        );
    }
    assert!(!expr.contains("lexer::span::{Span, MAX_DEPTH}"));
    // one Depth hand-off record per completed child: the `Done` carries
    // it whole (no parser field between producer and reader)
    let start = frame.find("pub(crate) enum Done {").unwrap();
    let end = frame[start..].find("\n}").unwrap() + start;
    let done_enum = &frame[start..end];
    let depth_slots = done_enum
        .lines()
        .filter(|l| !l.trim_start().starts_with("///"))
        .filter(|l| l.contains("Depth"))
        .count();
    assert_eq!(
        depth_slots, 12,
        "one Depth hand-off record per completed child"
    );
}

/// one lane a chain sits in: its name, the wrapper that places a chain
/// in it, and the structural AST parents the lane adds around the chain
type Lane = (&'static str, fn(&str) -> String, usize);

/// The six lanes a prefix or postfix chain sits in, each with the
/// structural AST parents the lane adds around it: the function body
/// `Block`, plus the statement node for `let` / assignment / `return`.
/// A top-level `const` adds none — its expression frame's own charge is
/// the chain's whole surrounding.
fn chain_lanes() -> [Lane; 6] {
    [
        (
            "bare statement",
            |e| format!("function f() -> nil {{ {e}; }}\n"),
            1,
        ),
        (
            "tail expression",
            |e| format!("function f() -> nil {{ {e} }}\n"),
            1,
        ),
        ("top-level const", |e| format!("const x = {e};\n"), 0),
        (
            "let initializer",
            |e| format!("function f() -> nil {{ let x = {e}; }}\n"),
            2,
        ),
        (
            "assignment rhs",
            |e| format!("function f() -> nil {{ x = {e}; }}\n"),
            2,
        ),
        (
            "return value",
            |e| format!("function f() -> nil {{ return {e}; }}\n"),
            2,
        ),
    ]
}

fn unary_chain(n: usize) -> String {
    format!("{}1", "!".repeat(n))
}

fn field_chain(n: usize) -> String {
    format!("a{}", ".b".repeat(n))
}

/// The prefix sweep asks the one depth door with its frame's own charge
/// — the mirror of the postfix link check (`AtomFrame::over_link`): in
/// every lane a unary chain and a field chain of the same length share
/// one boundary, and the crossing is one row with no cascade.
#[test]
fn prefix_and_postfix_chains_share_the_boundary() {
    let cap = rut_ast::lexer::MAX_DEPTH as usize;
    for (lane, wrap, around) in chain_lanes() {
        let fits = cap - around;
        for (name, chain) in [
            ("unary", unary_chain as fn(usize) -> String),
            ("field", field_chain as fn(usize) -> String),
        ] {
            let (_, diags) = parse(&wrap(&chain(fits)));
            assert!(
                diags.is_empty(),
                "{lane}: {fits} {name} links parse clean: {diags:?}"
            );
            let (_, diags) = parse(&wrap(&chain(fits + 1)));
            assert_eq!(
                diags.len(),
                1,
                "{lane}: {} {name} links are one row and no cascade: {diags:?}",
                fits + 1
            );
            assert_eq!(
                diags[0].message, "nesting too deep",
                "{lane}: the one row is the depth verdict: {diags:?}"
            );
        }
    }
    // The three lanes that add no node around the expression: the row
    // anchors at the first operator the expression itself cannot hold —
    // the 64th `!` inside a function body (the body Block is one parent),
    // the 65th at the top level.
    let cap32 = rut_ast::lexer::MAX_DEPTH;
    for src in [
        format!("function f() -> nil {{ {}1; }}\n", "!".repeat(cap)),
        format!("function f() -> nil {{ {}1 }}\n", "!".repeat(cap)),
    ] {
        let lo = src.find('!').unwrap() as u32 + cap32 - 1;
        assert_one_depth_at(&src, lo, "!");
    }
    let src = format!("const x = {}1;\n", "!".repeat(cap + 1));
    let lo = src.find('!').unwrap() as u32 + cap32;
    assert_one_depth_at(&src, lo, "!");
}
