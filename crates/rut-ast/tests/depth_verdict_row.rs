//! THE ONE-VERDICT RULE (the fault-row law, clause b): the depth
//! verdict is one row at one mark — `Parser::report_depth` emits it
//! once per parse and answers its panel index, and every fence of the
//! verdict (the refusal's and each escalation's) is built at that
//! mark, so the surviving `ErrorNode` carries the row. The panel is
//! untouched: still exactly one `nesting too deep` row per input, at
//! the same crossing anchor as before.

mod common;

use common::parse;
use rut_ast::lexer::diag::Diag;
use rut_ast::{AnyHandle, Ast, Span};

/// the verdict's message — `DEEP_MSG` is crate-private, the panel
/// spells it
const DEEP: &str = "nesting too deep";

/// every fence in the tree — `(span, row messages)` in walk order
fn fences(ast: &Ast, h: AnyHandle, out: &mut Vec<(Span, Vec<String>)>) {
    if let Some(e) = h.downcast::<rut_ast::ErrorNode>() {
        let node = e.get(ast);
        let rows = node.diags.iter().map(|d| d.message.clone()).collect();
        out.push((node.span, rows));
    }
    h.children(ast, &mut |c| fences(ast, c, out));
}

fn fences_of(src: &str) -> Vec<(Span, Vec<String>)> {
    let (doc, _) = parse(src);
    let mut out = Vec::new();
    fences(doc.ast(), doc.ast().root().any(), &mut out);
    out
}

/// The class D assertions: the panel keeps its one verdict row, at
/// least one fence carries it (the refusal's and each escalation's are
/// all built at the verdict's mark), and no fence in the tree is
/// row-less — the over-depth shapes have no other fault class.
fn assert_verdict_travels(key: &str, src: &str) {
    let (_, panel) = parse(src);
    let verdicts: Vec<&Diag> = panel.iter().filter(|d| d.message == DEEP).collect();
    assert_eq!(
        verdicts.len(),
        1,
        "{key}: exactly one verdict row in the panel: {panel:?}"
    );
    let fences = fences_of(src);
    assert!(
        !fences.is_empty(),
        "{key}: an over-depth parse leaves a fence: {fences:?}"
    );
    assert!(
        fences
            .iter()
            .any(|(_, rows)| rows.iter().any(|m| m == DEEP)),
        "{key}: the verdict rides a fence: {fences:?}"
    );
    assert!(
        fences.iter().all(|(_, rows)| !rows.is_empty()),
        "{key}: every fence carries its fault's row: {fences:?}"
    );
}

/// The class D shape families, keyed `family/variant` — the 64-deep
/// openers and unary chains (the recovery-shape table's class D).
fn depth_shapes() -> Vec<(String, String)> {
    let mut shapes: Vec<(String, String)> = Vec::new();
    for (family, open) in [("paren", "("), ("bracket", "[")] {
        let run = open.repeat(64);
        for (variant, src) in [
            ("const-init", format!("const x = {run}1;")),
            ("let-in-fn", format!("function f() {{ let x = {run}1; }}")),
            ("return", format!("function f() {{ return {run}1; }}")),
            ("call-arg", format!("function f() {{ g({run}1); }}")),
            (
                "when-scrutinee",
                format!("function f() {{ when ({run}1) {{ -> 2 }} }}"),
            ),
            (
                "a-b-inside",
                format!("function f() {{ let x = {run}a b; }}"),
            ),
            // NOTE: the `let x = …` truncated twin is NOT a verdict
            // shape — a module-level `let` is refused at its head
            // before any frame pushes, and its fence carries the
            // refusal row through the ordinary rows-since-mark rule.
            ("const-truncated", format!("const x = {run}")),
        ] {
            shapes.push((format!("{family}/{variant}"), src));
        }
    }
    for (family, op) in [("neg", "-"), ("not", "!")] {
        let run = op.repeat(64);
        for (variant, src) in [
            ("let", format!("function f() {{ let x = {run}1; }}")),
            ("bare", format!("function f() {{ let x = {run}; }}")),
            ("a-b", format!("function f() {{ let x = {run}a b; }}")),
        ] {
            shapes.push((format!("{family}/{variant}"), src));
        }
    }
    // NOTE: the `-(60 opens` and `f(f(…` twins stay UNDER the depth
    // cap (no verdict fires — their fences carry rows through the
    // ordinary rows-since-mark rule), so they are not verdict shapes.
    shapes
}

#[test]
fn every_class_d_shape_carries_the_verdict_row() {
    for (key, src) in depth_shapes() {
        assert_verdict_travels(&key, &src);
    }
}

#[test]
fn the_single_fault_shapes_have_exactly_one_row() {
    // the pure opener shapes fault once: the panel is the verdict row
    // alone — the same one row as before this law
    for open in ["(", "["] {
        let src = format!("const x = {}1;", open.repeat(64));
        let (_, panel) = parse(&src);
        assert_eq!(panel.len(), 1, "one row total: {panel:?}");
        assert_eq!(panel[0].message, DEEP);
    }
}

#[test]
fn an_over_depth_statement_fences_at_the_verdict_mark() {
    // 32 nested whiles: the refusal fires at the 32nd `while` and the
    // statement's own shallow fence (`over_stmt_depth`) rides the same
    // mark — the verdict row travels with it.
    let cond = "true";
    let src = format!(
        "function f() -> nil {{\n{}    let x = 1;\n{}}}\n",
        format!("    while ({cond}) {{\n").repeat(32),
        "    }\n".repeat(32)
    );
    assert_verdict_travels("nested-whiles", &src);
}

#[test]
fn the_verdict_survives_a_flood_before_it() {
    // 40 stray `;` overflow the panel first; the verdict is the exempt
    // row — it evicts the last retained row and its mark still names
    // its own row (law 7: an eviction must not steal the verdict's
    // fence row).
    let flood = ";".repeat(40);
    let src = format!("{flood}function f() {{ let x = {}1; }}", "(".repeat(64));
    let (_, panel) = parse(&src);
    let verdicts: Vec<&Diag> = panel.iter().filter(|d| d.message == DEEP).collect();
    assert_eq!(
        verdicts.len(),
        1,
        "exactly one verdict row past the cap: {panel:?}"
    );
    let carriers = fences_of(&src)
        .into_iter()
        .filter(|(_, rows)| rows.iter().any(|m| m == DEEP))
        .count();
    assert!(carriers >= 1, "the verdict rides a fence past the cap");
}

#[test]
fn the_verdict_survives_a_flood_after_it() {
    // the reverse order: the verdict lands early (a clean panel holds
    // it at index 0); the flood then fills the cap behind it — the
    // fences built at the verdict's mark still carry the row.
    let flood = ";".repeat(40);
    let src = format!("function f() {{ let x = {}1; }}{flood}", "(".repeat(64));
    let (_, panel) = parse(&src);
    let verdicts: Vec<&Diag> = panel.iter().filter(|d| d.message == DEEP).collect();
    assert_eq!(verdicts.len(), 1, "exactly one verdict row: {panel:?}");
    let carriers = fences_of(&src)
        .into_iter()
        .filter(|(_, rows)| rows.iter().any(|m| m == DEEP))
        .count();
    assert!(carriers >= 1, "the verdict rides a fence behind the flood");
}
