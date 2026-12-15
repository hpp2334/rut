use rut_ir::sym::Interner;
use rut_ir::types::*;
use rut_ir::Name;

fn row(names: &mut Interner, text: &str, kind: TyKind) -> RutType {
    RutType {
        name: Name::new(names.intern(text), text),
        inst: None,
        kind,
    }
}

#[test]
fn the_eq_law_table_mirrors_the_book() {
    let t = TypeTable::boot();
    assert_eq!(t.eq_law_of(TY_I64), EqLaw::Prim(PrimTy::I64));
    assert_eq!(t.eq_law_of(TY_BOOL), EqLaw::Prim(PrimTy::Bool));
    assert_eq!(t.eq_law_of(TY_STR), EqLaw::Str);
    assert_eq!(t.eq_law_of(TY_BYTES), EqLaw::Bytes);
    assert_eq!(t.eq_law_of(TY_NIL), EqLaw::Ref);
    assert_eq!(t.eq_law_of(TY_OPAQUE), EqLaw::Ref);
    assert_eq!(t.eq_law_of(TY_OPT_STR), EqLaw::Opt);
    // the poison row takes the arm today's compare took
    assert_eq!(t.eq_law_of(TY_ERR), EqLaw::Ref);
}

#[test]
fn every_cell_kind_is_by_reference() {
    let mut names = Interner::new();
    let mut t = TypeTable::new_module(1);
    let arr = t.intern(row(&mut names, "[i64]", TyKind::Array { elem: TY_I64 }));
    let map = t.intern(row(
        &mut names,
        "map<i64, i64>",
        TyKind::Map {
            key: TY_I64,
            val: TY_I64,
        },
    ));
    let green = Name::new(names.intern("Green"), "Green");
    let en = t.intern(row(
        &mut names,
        "Light",
        TyKind::Enum {
            members: vec![(green, 0)],
        },
    ));
    let f = t.intern(row(
        &mut names,
        "fn(i64) -> nil",
        TyKind::Fn {
            params: vec![TY_I64],
            ret: TY_NIL,
        },
    ));
    let st = t.intern(row(&mut names, "P", TyKind::Struct { fields: vec![] }));
    let tup = t.intern(row(
        &mut names,
        "(i64, i64)",
        TyKind::Struct { fields: vec![] },
    ));
    let opt = t.intern(row(&mut names, "?i64", TyKind::Opt { elem: TY_I64 }));
    assert_eq!(t.eq_law_of(arr), EqLaw::Ref);
    assert_eq!(t.eq_law_of(map), EqLaw::Ref);
    assert_eq!(t.eq_law_of(en), EqLaw::Ref);
    assert_eq!(t.eq_law_of(f), EqLaw::Ref);
    assert_eq!(t.eq_law_of(st), EqLaw::Ref);
    assert_eq!(t.eq_law_of(tup), EqLaw::Ref);
    assert_eq!(t.eq_law_of(opt), EqLaw::Opt);
}

#[test]
fn the_opt_law_spells_names() {
    assert_eq!(OptLaw::Prim(PrimTy::I64).to_string(), "i64");
    assert_eq!(OptLaw::Str.to_string(), "str");
    assert_eq!(OptLaw::Bytes.to_string(), "bytes");
    assert_eq!(OptLaw::Ref.to_string(), "ref");
}
