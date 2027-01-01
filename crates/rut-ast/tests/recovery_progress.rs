//! Parser progress and the single depth authority: every depth-refusal
//! path makes progress and terminates, with one `nesting too deep`
//! diagnostic and no cascade; balanced depth anchors stay exact; the
//! lexer never emits `nesting too deep`.

use std::sync::mpsc;
use std::time::Duration;

use rut_ast::lexer::lexer::Lexer;
use rut_ast::lexer::span::Span;

fn lex(
    src: &str,
) -> (
    Vec<rut_ast::lexer::token::Token>,
    Vec<rut_ast::lexer::diag::Diag>,
) {
    let out = Lexer::new(src).run();
    (out.toks, out.diags)
}

fn parse_bounded(src: String) -> (rut_ast::Doc, Vec<rut_ast::lexer::diag::Diag>) {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let doc = rut_ast::parser::parse_with_recover(src, &mut rut_ast::Interner::new());
        let diags = doc.ast().errors().to_vec();
        let _ = tx.send((doc, diags));
    });
    rx.recv_timeout(Duration::from_secs(2))
        .expect("parser must terminate promptly on malformed deep input")
}

fn assert_depth_bounded(src: &str) {
    let (_, diags) = parse_bounded(src.to_string());
    let depth: Vec<_> = diags
        .iter()
        .filter(|d| d.message == "nesting too deep")
        .collect();
    assert_eq!(depth.len(), 1, "exactly one depth row: {diags:?}");
    assert_eq!(
        diags.len(),
        1,
        "bounded diagnostics (one depth row, no cascade): {diags:?}"
    );
}

#[test]
fn hang_paren_run_terminates() {
    assert_depth_bounded(&format!("const x = {}1;", "(".repeat(64)));
    assert_depth_bounded(&format!(
        "function f() -> nil {{ let x = {}1; }}",
        "(".repeat(63)
    ));
}

#[test]
fn hang_tuple_run_terminates() {
    assert_depth_bounded(&format!("const x = {}1;", "(a, ".repeat(64)));
}

#[test]
fn hang_when_run_terminates() {
    assert_depth_bounded(&format!("const x = {}1;", "when (1) { _ -> ".repeat(32)));
}

#[test]
fn nested_if_malformed_chain_terminates() {
    assert_depth_bounded(&format!(
        "function f() -> nil {{ {}1; {} }}",
        "if (true) { ".repeat(32),
        "}".repeat(32)
    ));
    assert_depth_bounded(&format!(
        "function f() -> nil {{ {}let x = ; {} }}",
        "if (true) { ".repeat(32),
        " }".repeat(32)
    ));
}

#[test]
fn balanced_anchors_are_unchanged() {
    // 64th `(` anchors (balanced) — the parser's structural crossing.
    let src = format!("const x = {}1{};", "(".repeat(64), ")".repeat(64));
    let (_, diags) = parse_bounded(src.clone());
    let depth: Vec<_> = diags
        .iter()
        .filter(|d| d.message == "nesting too deep")
        .collect();
    assert_eq!(depth.len(), 1, "{diags:?}");
    let lo = src.rfind('(').unwrap() as u32;
    assert_eq!(depth[0].span, Span::new(lo, lo + 1), "{diags:?}");

    // 32nd `if` / `while` anchor.
    for (kw, cond) in [("if", "true"), ("while", "false")] {
        let block = format!(
            "function f() -> nil {{\n{}    let x = 1;\n{}}}\n",
            format!("    {kw} ({cond}) {{\n").repeat(32),
            "    }\n".repeat(32)
        );
        let (_, diags) = parse_bounded(block.clone());
        let depth: Vec<_> = diags
            .iter()
            .filter(|d| d.message == "nesting too deep")
            .collect();
        assert_eq!(depth.len(), 1, "{kw}: {diags:?}");
        let lo = block.rfind(kw).unwrap() as u32;
        assert_eq!(
            depth[0].span,
            Span::new(lo, lo + kw.len() as u32),
            "{kw}: {diags:?}"
        );
    }
}

#[test]
fn depth_fenced_async_body_preserves_poison_and_anchor() {
    // 62 parens leave exactly the async Block's `{` on budget; the 63rd
    // crosses on that `{` and the depth-fenced AsyncBody stays poisoned.
    let ok = format!(
        "const f = {}async {{}}{};\n",
        "(".repeat(62),
        ")".repeat(62)
    );
    let (_, diags) = parse_bounded(ok);
    assert!(
        diags.is_empty(),
        "62 parens + async body parse clean: {diags:?}"
    );
    let src = format!(
        "const f = {}async {{}}{};\n",
        "(".repeat(63),
        ")".repeat(63)
    );
    let (_, diags) = parse_bounded(src.clone());
    let depth: Vec<_> = diags
        .iter()
        .filter(|d| d.message == "nesting too deep")
        .collect();
    assert_eq!(depth.len(), 1, "one depth row: {diags:?}");
    assert_eq!(diags.len(), 1, "no cascade: {diags:?}");
    let brace = src.find("async {").unwrap() as u32 + "async ".len() as u32;
    assert_eq!(&src[brace as usize..brace as usize + 1], "{");
    assert_eq!(
        depth[0].span,
        Span::new(brace, brace + 1),
        "the crossing async body opener anchors: {diags:?}"
    );
}

#[test]
fn raw_65_parens_anchor_the_64th() {
    let src = format!("const x = {}1{};", "(".repeat(65), ")".repeat(65));
    let (_, diags) = parse_bounded(src.clone());
    let depth: Vec<_> = diags
        .iter()
        .filter(|d| d.message == "nesting too deep")
        .collect();
    assert_eq!(depth.len(), 1, "{diags:?}");
    // 64th `(` from the start is the next-to-last opener before `1`.
    let one = src.find('1').unwrap();
    let lo = one as u32 - 2;
    assert_eq!(&src[lo as usize..lo as usize + 1], "(");
    assert_eq!(depth[0].span, Span::new(lo, lo + 1), "{diags:?}");
}

#[test]
fn lexer_never_emits_nesting_too_deep() {
    for src in [
        format!("{}1{}", "(".repeat(1000), ")".repeat(1000)),
        format!("const x: {}int64 = 0;", "Box<".repeat(1000)),
        "f\"{".repeat(1000),
        "(".repeat(1000),
    ] {
        let (_, diags) = lex(&src);
        assert!(
            !diags.iter().any(|d| d.message == "nesting too deep"),
            "the lexer emits no depth verdict: {diags:?}"
        );
    }
}
