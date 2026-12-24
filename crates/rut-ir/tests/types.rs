use rut_ir::{sym, sym::Interner, types::*, Name};

/// The poison row's boot facts: the id, the kind, the name, and the
/// boot-block position (boot ids are positional — rows append, and
/// the crossing `?T` lanes follow the Err row).
#[test]
fn boot_table_carries_the_err_row_then_the_opt_lanes() {
    let t = TypeTable::boot();
    assert_eq!(TY_ERR.as_bits(), 18, "the poison row, before the opt lanes");
    // boot ids are positional, rows append: the eleven crossing
    // `?prim` lanes sit at 19..=29, right after the Err row
    assert_eq!(BOOT_LEN, 30);
    assert_eq!(t.kind(TY_ERR), &TyKind::Err);
    // the row's id IS the well-known ERR row, and its label speaks
    assert_eq!(t.type_at(TY_ERR).name.id, rut_ir::sym::ERR);
    assert_eq!(t.type_at(TY_ERR).name.text.as_ref(), "<err>");
    // the rows appended after it: the crossing lanes at their ends
    assert_eq!(t.kind(TY_OPT_U8), &TyKind::Opt { elem: TY_U8 });
    assert_eq!(t.kind(TY_OPT_I32), &TyKind::Opt { elem: TY_I32 });
    assert_eq!(t.kind(TY_OPT_BOOL), &TyKind::Opt { elem: TY_BOOL });
    // boot is the table's prefix, and carries exactly `BOOT_LEN` rows
    assert_eq!(t.rows.len() as u32, BOOT_LEN);
}

/// The one-lane table: `opt_row` is the ONE home of "`?elem`'s boot
/// row" — a crossing elem answers its boot row, every other id
/// (`nil`, an opt itself, a non-crossing row) answers `None`.
#[test]
fn opt_row_answers_the_one_lane_table() {
    assert_eq!(opt_row(TY_I32), Some(TY_OPT_I32));
    assert_eq!(opt_row(TY_NIL), None, "`nil` has no `?nil` row");
    assert_eq!(opt_row(TY_OPT_I32), None, "a `?T` never nests");
    // every crossing elem has its lane, and the lane IS `Opt { elem }`
    let t = TypeTable::boot();
    for (elem, row) in CROSSING_ELEMS.iter().copied().zip(OPT_ROWS.iter().copied()) {
        assert_eq!(opt_row(elem), Some(row), "?{}", t.type_at(row).name.text);
        assert_eq!(t.kind(row), &TyKind::Opt { elem });
    }
    // the boot table carries exactly `BOOT_LEN` rows
    assert_eq!(t.rows.len() as u32, BOOT_LEN);
}

/// The eleven appended lanes at their boot positions, each the boot
/// row of its own elem — the primitive order, right after the Err row.
#[test]
fn the_eleven_crossing_lanes_are_boot_rows_of_their_elems() {
    let lanes = [
        (TY_U8, TY_OPT_U8),
        (TY_U16, TY_OPT_U16),
        (TY_U32, TY_OPT_U32),
        (TY_U64, TY_OPT_U64),
        (TY_I8, TY_OPT_I8),
        (TY_I16, TY_OPT_I16),
        (TY_I32, TY_OPT_I32),
        (TY_I64, TY_OPT_I64),
        (TY_F32, TY_OPT_F32),
        (TY_F64, TY_OPT_F64),
        (TY_BOOL, TY_OPT_BOOL),
        (TY_STR, TY_OPT_STR),
        (TY_BYTES, TY_OPT_BYTES),
        (TY_OPAQUE, TY_OPT_OPAQUE),
    ];
    let t = TypeTable::boot();
    for (elem, row) in lanes {
        assert_eq!(opt_row(elem), Some(row));
        assert_eq!(t.kind(row), &TyKind::Opt { elem });
        assert_eq!(
            t.type_at(row).name.text.as_ref(),
            format!("?{}", t.type_at(elem).name.text)
        );
    }
}

/// The poison name renders through the program's own tables — the
/// row name is the vocabulary, `type_name` is the join.
#[test]
fn type_name_renders_the_err_row() {
    let p = rut_ir::program::Program {
        types: TypeTable::boot(),
        yield_slot: vec![],
        ..rut_ir::program::Program::default()
    };
    assert_eq!(p.type_name(TY_ERR), "<err>");
}

/// Every rut-ir door answers the poison row without panicking —
/// the honest degrades (no cell, the `Any` repr, never crosses).
#[test]
fn doors_answer_the_err_row() {
    let t = TypeTable::boot();
    assert!(!t.is_ref(TY_ERR), "the poison type is not a cell");
    assert_eq!(t.repr_of(TY_ERR), Repr::Any);
    assert!(!t.crosses_boundary(TY_ERR));
    assert_eq!(t.elem_of(TY_ERR), ElemRepr::Plain(Repr::Any));
}

/// `elem_of` is the array-side twin of `repr_of`: a `[?p]` element rides
/// the primitive-optional store (`OptValue`); every other element keeps
/// its type's own slot class (`Plain`).
#[test]
fn elem_of_is_the_array_side_twin_of_repr_of() {
    let t = TypeTable::boot();
    assert_eq!(t.elem_of(TY_I64), ElemRepr::Plain(Repr::Prim(PrimTy::I64)));
    assert_eq!(t.elem_of(TY_STR), ElemRepr::Plain(Repr::Ref));
    assert_eq!(t.elem_of(TY_NIL), ElemRepr::Plain(Repr::Any));
    assert_eq!(
        t.elem_of(TY_OPT_STR),
        ElemRepr::Plain(Repr::Ref),
        "a reference payload keeps the cell backing"
    );

    let mut names = Interner::new();
    let mut types = TypeTable::boot();
    let opt_i64 = types.intern(RutType {
        name: Name::new(names.intern("?i64"), "?i64"),
        inst: None,
        kind: TyKind::Opt { elem: TY_I64 },
    });
    let opt_opt_i64 = types.intern(RutType {
        name: Name::new(names.intern("??i64"), "??i64"),
        inst: None,
        kind: TyKind::Opt { elem: opt_i64 },
    });
    assert_eq!(types.elem_of(opt_i64), ElemRepr::OptValue(PrimTy::I64));
    assert!(types.elem_of(opt_i64).is_opt());
    assert_eq!(types.elem_of(opt_opt_i64), ElemRepr::Plain(Repr::Ref));
    assert!(!types.elem_of(opt_opt_i64).is_opt());
}

/// The IR dump spells reprs by name.
#[test]
fn the_reprs_spell_names() {
    assert_eq!(Repr::Prim(PrimTy::I64).to_string(), "i64");
    assert_eq!(Repr::Ref.to_string(), "ref");
    assert_eq!(Repr::Any.to_string(), "any");
    assert_eq!(ElemRepr::Plain(Repr::Ref).to_string(), "ref");
    assert_eq!(ElemRepr::OptValue(PrimTy::I64).to_string(), "opt(i64)");
    assert_eq!(ElemRepr::OptRaw(PrimTy::U8).to_string(), "raw(u8)");
}

/// `intern` dedups over the one table on the structural key
/// `(name.id, inst, kind)`: an equal row answers the first one's id,
/// a `push` is always fresh — and the first minted row lands right
/// after the boot prefix (the id is final at its mint).
#[test]
fn intern_dedups_over_the_one_table() {
    fn row(name: Name) -> RutType {
        RutType {
            name,
            inst: None,
            kind: TyKind::Struct {
                fields: vec![FieldInfo {
                    name: Name::new(sym::TUPLE, "0"),
                    ty: TY_I32,
                    vis: FieldVis::Pub,
                    is_const: false,
                }],
            },
        }
    }
    let mut types = TypeTable::boot();
    let name = Name::new(sym::TUPLE, "(i32)");
    let one = types.intern(row(name.clone()));
    assert_eq!(
        one.as_bits(),
        BOOT_LEN,
        "the first row past the boot prefix"
    );
    let again = types.intern(row(name.clone()));
    assert_eq!(one, again, "an equal row answers the first one's id");
    let fresh = types.push(row(name));
    assert_ne!(fresh, one, "`push` never dedups");
    assert_eq!(fresh.as_bits(), BOOT_LEN + 1);
}
