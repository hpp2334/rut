//! The one-budget flood law (law 6): a suppressed diagnostic row
//! allocates NOTHING. One million top-level `;` / `)` tokens each
//! produce one driver turn per token, but once the budget overflows the
//! lazy `push_with` never builds a message — the whole parse allocates
//! a bounded handful of times (the token/comment vectors, the
//! close-ahead table, the append-only arenas' amortized growth), and
//! the panel is exactly the cap plus one summary row. One million `(`
//! tokens are consumed by ONE balanced-run recovery (no frames, no
//! cascade): the panel is the single located refusal.

use rut_ast::lexer::diag::{Diag, DIAG_MAX, DIAG_SUMMARY};
use rut_ast::Doc;
use rut_ast::Interner;

mod common;
use common::count_allocs;

fn parse(src: String) -> Doc {
    Doc::parse(src, &mut Interner::new())
}

fn assert_capped(errors: &[Diag]) {
    assert_eq!(
        errors.len(),
        DIAG_MAX + 1,
        "want 32 rows plus the summary, got {}: {errors:?}",
        errors.len()
    );
    let last = errors.last().expect("a panel row");
    assert_eq!(last.message, DIAG_SUMMARY, "summary is last: {errors:?}");
}

#[test]
fn a_million_stray_semicolons_flood_bounded_with_a_capped_panel() {
    let (allocs, doc) = count_allocs(|| parse(";".repeat(1_000_000)));
    assert_capped(doc.ast().errors());
    assert!(
        allocs <= 2_000,
        "a suppressed row allocates nothing: the whole 1M-token parse \
         must stay under 2,000 allocations, got {allocs}"
    );
}

#[test]
fn a_million_stray_closers_flood_bounded_with_a_capped_panel() {
    let (allocs, doc) = count_allocs(|| parse(")".repeat(1_000_000)));
    assert_capped(doc.ast().errors());
    assert!(
        allocs <= 2_000,
        "a suppressed row allocates nothing: the whole 1M-token parse \
         must stay under 2,000 allocations, got {allocs}"
    );
}

#[test]
fn a_million_openers_are_one_recovery_with_one_row() {
    // one balanced-run recovery consumes the whole `(` run — no frames
    // are pushed, so no depth verdict fires; the panel is the one
    // located refusal at the opener, and the parse stays bounded.
    let (allocs, doc) = count_allocs(|| parse("(".repeat(1_000_000)));
    let errors = doc.ast().errors();
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert_eq!(errors[0].message, "expected a declaration, found `(`");
    assert_eq!((errors[0].span.lo, errors[0].span.hi), (0, 1));
    assert!(
        allocs <= 2_000,
        "the balanced-run recovery must stay under 2,000 allocations, got {allocs}"
    );
}
