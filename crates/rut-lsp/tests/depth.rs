//! Depth guards' gate — an over-deep document never overflows the host
//! stack in the AST walkers or the LSP query lanes: analysis answers
//! bounded diagnostics without aborting, and hover/completion/inlay
//! stay responsive on a partial deep document.

mod common;

use common::*;

/// a 3000-link field chain — far past the parser's `MAX_DEPTH`, so a
/// clean-tree parse never even builds it; the walkers must stay bounded
/// even on a recovered tree.
fn field_chain_source(links: usize) -> String {
    format!(
        "function f(p: int32) -> int32 {{\n    return p{};\n}}\n",
        ".x".repeat(links)
    )
}

/// 400 nested `if` blocks — the same defense for statement walks.
fn nested_if_source(levels: usize) -> String {
    format!(
        "function f() -> int32 {{\n{}{}{}\n}}\n",
        "if (true) { ".repeat(levels),
        "return 1; ",
        "}".repeat(levels),
    )
}

#[test]
fn over_deep_field_chain_analysis_is_bounded() {
    let mut s = S::boot();
    let src = field_chain_source(3000);
    let a = s.analyze("file:///t/deep_field.rut", &src);
    let diags = a["diags"]
        .as_array()
        .expect("the diag array rides the envelope");
    assert!(!diags.is_empty(), "over-depth source must report: {a}");
    assert!(
        diags.len() <= 64,
        "over-depth diagnostics stay bounded: {}",
        diags.len()
    );
    assert!(
        diags.iter().any(|d| d["message"]
            .as_str()
            .is_some_and(|m| m.contains("nesting too deep"))),
        "the depth verdict is reported: {a}"
    );
}

#[test]
fn over_deep_nested_if_analysis_is_bounded() {
    let mut s = S::boot();
    let src = nested_if_source(400);
    let a = s.analyze("file:///t/deep_if.rut", &src);
    let diags = a["diags"]
        .as_array()
        .expect("the diag array rides the envelope");
    assert!(!diags.is_empty(), "over-depth source must report: {a}");
    assert!(
        diags.len() <= 64,
        "over-depth diagnostics stay bounded: {}",
        diags.len()
    );
    assert!(
        diags.iter().any(|d| d["message"]
            .as_str()
            .is_some_and(|m| m.contains("nesting too deep"))),
        "the depth verdict is reported: {a}"
    );
}

#[test]
fn hover_completion_and_inlay_respond_on_a_partial_deep_doc() {
    let mut s = S::boot();
    let uri = "file:///t/partial_deep.rut";
    // unclosed function + deep chain: a recovered tree with no clean
    // guarantee behind the walkers
    let src = format!(
        "function f() {{\n    let p = 1;\n    let x = p{};\n",
        ".x".repeat(3000)
    );
    let a = s.analyze(uri, &src);
    assert!(
        !a["diags"].as_array().expect("diag array").is_empty(),
        "partial deep doc must report: {a}"
    );

    // hover the `p` on line 2 (0-based), column 12
    let h = s.hover_pos(uri, 2, 12);
    assert!(h.is_null() || h.is_object(), "hover answers: {h}");

    // completion right after `p` on the deep line — still responds
    let items = s.complete_pos(uri, &src, 2, 13);
    assert!(
        items.len() <= 4096,
        "completion stays bounded: {}",
        items.len()
    );

    // the inlay pass walks the same bodies and must also return
    let hints = s.inlay_all(uri, &src);
    assert!(hints.len() <= 4096, "inlay stays bounded: {}", hints.len());
}
