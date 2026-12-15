//! The spelling law's structural half: two map rows spelling the same
//! `map<K, V>` are one type (`spells_same`), a different value leaf is
//! not; the carried spelling lane re-mints a map through the ONE
//! constructor (`type_from_text`), and `map_key_ok` names the admitted
//! key set.

use rut_compiler::check::Ctx;
use rut_ir::types::{
    RutType, TyKind, TypeId, TY_BOOL, TY_BYTES, TY_ERR, TY_F64, TY_I32, TY_I64, TY_NIL, TY_STR,
    TY_U64,
};

/// Append a row to the test ctx's OWN block and spell its id — the
/// block law's push (the unit's rows always land in a block).
fn push_own(ctx: &mut Ctx, row: RutType) -> TypeId {
    let block = ctx.types.blocks[1].as_mut().expect("the own block");
    block.rows.push(row);
    TypeId::pack(1, (block.rows.len() - 1) as u32)
}

/// Two map rows spelling the same `map<K, V>` are one type; a
/// different value leaf is not.
#[test]
fn spells_same_compares_map_key_and_val() {
    let doc = rut_ast::parser::parse_with_recover(String::new());
    let mut ctx = Ctx::new(doc.ast());
    let name = ctx.interner.intern("map<i32, i32>");
    let a = push_own(
        &mut ctx,
        RutType {
            name,
            kind: TyKind::Map {
                key: TY_I32,
                val: TY_I32,
            },
        },
    );
    let b = push_own(
        &mut ctx,
        RutType {
            name,
            kind: TyKind::Map {
                key: TY_I32,
                val: TY_I32,
            },
        },
    );
    let other = ctx.interner.intern("map<i32, i64>");
    let c = push_own(
        &mut ctx,
        RutType {
            name: other,
            kind: TyKind::Map {
                key: TY_I32,
                val: TY_I64,
            },
        },
    );
    // the SAME interned name with a different leaf: `type_name`
    // cannot tell these apart, so only the Map `kind_spell` arm can
    let d = push_own(
        &mut ctx,
        RutType {
            name,
            kind: TyKind::Map {
                key: TY_I32,
                val: TY_I64,
            },
        },
    );
    assert_ne!(a, b, "the rows are distinct ids");
    assert!(
        ctx.spells_same(a, b),
        "the same key/val spelling is one type"
    );
    assert!(
        !ctx.spells_same(a, c),
        "a different value leaf is not the same type"
    );
    assert!(
        !ctx.spells_same(a, d),
        "a same-named row with a different value leaf is not the same type"
    );
}

/// The carried spelling lane re-mints a map through the one
/// constructor: `type_from_text("map<str, i32>")` is the same row a
/// source annotation would mint, and `map_key_ok` names the admitted
/// key set.
#[test]
fn type_from_text_round_trips_a_map() {
    let doc = rut_ast::parser::parse_with_recover(String::new());
    let mut ctx = Ctx::new(doc.ast());
    let spelled = ctx
        .type_from_text("map<str, i32>")
        .expect("the carried spelling re-mints");
    match ctx.types.kind(spelled) {
        TyKind::Map { key, val } => {
            assert_eq!(*key, TY_STR);
            assert_eq!(*val, TY_I32);
        }
        other => panic!("expected a map row, got {other:?}"),
    }
    let annotated = ctx.mk_map(TY_STR, TY_I32);
    assert_eq!(spelled, annotated, "one spelling, one structural row");

    // a nested optional value round-trips too
    let nested = ctx
        .type_from_text("map<bytes, ?i32>")
        .expect("nested value spelling resolves");
    match ctx.types.kind(nested) {
        TyKind::Map { key, val } => {
            assert_eq!(*key, TY_BYTES);
            assert!(matches!(ctx.types.kind(*val), TyKind::Opt { .. }));
        }
        other => panic!("expected a map row, got {other:?}"),
    }

    assert!(ctx.map_key_ok(TY_STR));
    assert!(ctx.map_key_ok(TY_BOOL));
    assert!(ctx.map_key_ok(TY_U64));
    assert!(!ctx.map_key_ok(TY_F64));
    assert!(!ctx.map_key_ok(TY_NIL));
    assert!(ctx.map_key_ok(TY_ERR), "the poison passes silently");
}
