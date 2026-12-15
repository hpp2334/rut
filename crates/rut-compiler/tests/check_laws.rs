use rut_compiler::check::Ctx;
use rut_ir::types::{
    RutType, TyKind, TypeId, TY_BOOL, TY_BYTES, TY_ERR, TY_F64, TY_I32, TY_I64, TY_NIL, TY_STR,
    TY_U64,
};
use rut_ir::Interner;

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
    let doc = rut_ast::parser::parse_with_recover(String::new(), &mut Interner::new());
    let text = doc.text(doc.span());
    let mut names = Interner::new();
    let mut ctx = Ctx::new(doc.ast(), text, &mut names);
    let name = ctx.mint("map<i32, i32>");
    let a = push_own(
        &mut ctx,
        RutType {
            name: name.clone(),
            inst: None,
            kind: TyKind::Map {
                key: TY_I32,
                val: TY_I32,
            },
        },
    );
    let b = push_own(
        &mut ctx,
        RutType {
            name: name.clone(),
            inst: None,
            kind: TyKind::Map {
                key: TY_I32,
                val: TY_I32,
            },
        },
    );
    let other = ctx.intern("map<i32, i64>");
    let other_label = rut_ir::Name::new(other, "map<i32, i64>");
    let c = push_own(
        &mut ctx,
        RutType {
            name: other_label,
            inst: None,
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
            inst: None,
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

/// The map constructor is structural: equal shapes intern to one row.
#[test]
fn map_constructor_interns_one_structural_row() {
    let doc = rut_ast::parser::parse_with_recover(String::new(), &mut Interner::new());
    let text = doc.text(doc.span());
    let mut names = Interner::new();
    let mut ctx = Ctx::new(doc.ast(), text, &mut names);
    let built = ctx.mk_map(TY_STR, TY_I32);
    let annotated = ctx.mk_map(TY_STR, TY_I32);
    assert_eq!(built, annotated, "one shape, one structural row");
    match ctx.types.kind(built) {
        TyKind::Map { key, val } => {
            assert_eq!(*key, TY_STR);
            assert_eq!(*val, TY_I32);
        }
        other => panic!("expected a map row, got {other:?}"),
    }
    let opt = ctx.mk_opt(TY_I32);
    let nested = ctx.mk_map(TY_BYTES, opt);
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
