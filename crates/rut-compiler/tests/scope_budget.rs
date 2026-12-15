//! The scope budget's falsifier (the id law's acceptance pin): the
//! allocation door refuses AT `MAX_SCOPE` — scope 4095 is the
//! RESERVED sentinel scope (`HOST_BOX_TID`'s unreachable home, never
//! mounted) — with the budget diagnostic naming the ceiling, and the
//! counter stays put. The last legal scope (`MAX_SCOPE - 1`, 4094)
//! still allocates.

use rut_compiler::session::Session;
use rut_compiler::testing::alloc_scope_probe;

#[test]
fn the_scope_budget_refuses_at_the_sentinel_scope() {
    // AT the budget: the refusal — no scope (the `Err`), the
    // diagnostic, no counter movement
    let session = Session::default();
    let refused = alloc_scope_probe(&session, rut_ir::id::MAX_SCOPE as rut_ir::ScopeId);
    let diag = refused.expect_err("the sentinel scope is never handed out");
    assert!(
        diag.msg
            .contains("the module graph exceeds the scope budget (4095)"),
        "the refusal names the budget: {diag:?}"
    );

    // the last legal scope still allocates (scopes 1..=4094 are
    // module scopes): the probe answers the counter's own value —
    // the handed-out scope IS the `next_scope` it was given — and
    // quietly (no budget `Err`)
    let scope = alloc_scope_probe(&session, (rut_ir::id::MAX_SCOPE - 1) as rut_ir::ScopeId)
        .expect("a legal allocation is quiet");
    assert_eq!(
        scope,
        (rut_ir::id::MAX_SCOPE - 1) as rut_ir::ScopeId,
        "the handed-out scope is the counter's own value"
    );
}
