//! The intrinsic lowering table's completeness law: every intrinsic
//! item the live engine surface declares has exactly one row; every
//! row names a declared item. The two "no members" types carry none —
//! the weave and the VM mint them.

use rut_compiler::testing::{entry, ENTRIES};
use rut_ir::sym::{self, IdentId};

#[test]
fn every_intrinsic_item_has_one_lowering() {
    let items: &[(Option<IdentId>, IdentId)] = &[
        (Some(sym::STACK_TRACE), sym::CAPTURE),
        (Some(sym::STACK_TRACE), sym::LEN),
        (Some(sym::STACK_TRACE), sym::NAME),
        (Some(sym::STACK_TRACE), sym::LINE),
        (Some(sym::STACK_TRACE), sym::COL),
        (Some(sym::STACK_TRACE), sym::RENDER),
        (Some(sym::WEAK), sym::NEW),
        (Some(sym::WEAK), sym::UPGRADE),
        (None, sym::PANIC),
        (None, sym::ENCODE_UTF8),
        (None, sym::DECODE_UTF8),
        (None, sym::DECODE_UTF8_LOSSY),
    ];
    for &(owner, name) in items {
        assert!(
            entry(owner, name).is_some(),
            "intrinsic item `{owner:?}::{name:?}` has no lowering"
        );
    }
    for e in ENTRIES {
        assert!(
            items.iter().any(|&(o, n)| o == e.owner && n == e.name),
            "lowering `{:?}::{:?}` names no declared item",
            e.owner,
            e.name
        );
    }
    // exactly one row per item — no duplicate keys
    for (i, a) in ENTRIES.iter().enumerate() {
        assert!(
            !ENTRIES[..i]
                .iter()
                .any(|b| a.owner == b.owner && a.name == b.name),
            "duplicate lowering for `{:?}::{:?}`",
            a.owner,
            a.name
        );
    }
    // the memberless types have no rows
    assert!(ENTRIES.iter().all(|e| e.owner != Some(sym::FUTURE)));
    assert!(ENTRIES
        .iter()
        .all(|e| e.owner != Some(sym::DISPOSAL_CONTEXT)));
}
