//! rut-fmt — the rut source formatter. The
//! language's own meaning-preserving pretty printer.
//!
//! The formatter is an **AST reprint** (`pretty(ast)`), not a
//! token-stream pass: every item, statement, expression and type
//! reprints from the typed arena in canonical house layout, and the
//! source's **comments** — which the AST deliberately drops (the law:
//! "formatting fidelity is the formatter's job") — are recorded in the
//! lexer's one `Comment` table, turned into printer runs by [`comments`],
//! and re-attached verbatim.
//!
//! The one fidelity loss the AST carries is reconstructed: source
//! parens (the AST is the precedence-reduced grouping — absent
//! parens are re-emitted exactly where the parse's grouping would be
//! flattened; the op-level table lives in [`printer`]). Literals are
//! NOT re-derived: they reprint VERBATIM as span×src slices — the
//! LSP verbatim law's fmt twin. Radix, underscores, exponent shapes,
//! escape spellings, and raw-string hash levels survive exactly; the
//! one composite (the f-string) slices its delimiters, literal chunks
//! and interpolations verbatim from the source by their spans. The
//! formatter re-derives nothing.
//!
//! What it does NOT do: it never changes program meaning — every test
//! run proves the formatted output parses clean, reparses to the same
//! tree (`fmt(fmt(x)) == fmt(x)`) and RUNS the same (VM-verified
//! probes, `tests/semantic_equiv.rs`).

pub mod comments;
pub mod printer;
pub mod style;

pub use comments::CommentRun;
pub use style::Style;

use rut_ast::lexer::diag::Diag;
use rut_ast::Interner;

/// Format one rut source.
///
/// `src` is the raw source: `Doc::parse` owns the untouched raw text
/// every span indexes, so comment reattachment, the printer, and the
/// lexer's raw line table all share the same raw offsets.
///
/// Errors are the frontend's own diagnostics (lex + parse), spans into
/// the raw text: a source with diags is refused, never guessed
/// at — `is_clean` is the gate, `ast.errors()` the full report (the
/// recovering parse collects every diag, not just the first). The
/// caller renders them (`rut fmt` labels the group with the real path).
pub fn format(src: &str, style: &Style) -> Result<String, Vec<Diag>> {
    let doc = rut_ast::Doc::parse(src.to_string(), &mut Interner::new());
    let ast = doc.ast();
    if !ast.is_clean() {
        return Err(ast.errors().to_vec());
    }
    // the whole raw text the Doc owns — every span indexes it
    let text = doc.text(doc.span());
    // the leaf layer on demand: the lexer's production output over the
    // same raw text supplies tokens, comments, and the raw line table
    // in one pass; the leaf lex's diag rows are unread — the
    // formatter's own report is `ast.errors()` from the doc's parse
    let mut lex_diags = rut_ast::lexer::diag::DiagBudget::new();
    let leaf = rut_ast::lexer::Lexer::new(text).run(&mut lex_diags);
    let runs = comments::runs_from_comments(&leaf.comments, &leaf.toks, &leaf.line_starts);
    let printer = printer::P::new(ast, text, style, runs, &doc, &leaf.toks);
    printer.print_module()
}
