use rut_ir::{sym::Interner, types::*, Name};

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
    // boot is block 0, mounted under the boot scope, and carries
    // exactly `BOOT_LEN` rows
    let block = t.blocks[0].as_ref().expect("boot block mounted");
    assert_eq!(block.rows.len() as u32, BOOT_LEN);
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
    assert_eq!(
        t.blocks[0].as_ref().expect("boot block mounted").rows.len() as u32,
        BOOT_LEN
    );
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
    let mut types = TypeTable::new_module(1);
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

/// One block per scope: an export record that re-ships a
/// dependency's block never displaces the copy an earlier export
/// record registered.
/// Three registrations of scope 2 used to leave two stale copies in
/// the table, and the middle one — sitting right above scope 3's
/// own block — still read as "registered", so a structural spelling
/// of one of its rows came back spelled through scope 3. Link maps
/// such an id past scope 3's real block.
#[test]
fn use_block_registers_one_block_per_scope() {
    fn row(names: &mut Interner, n: &str) -> RutType {
        RutType {
            name: Name::new(names.intern(n), n),
            inst: None,
            kind: TyKind::Opt { elem: TY_U64 },
        }
    }
    let mut names = Interner::new();
    let mut t = TypeTable::new_module(1);
    // x's exports: dep's block, then x's own
    t.use_block(vec![
        (2, vec![row(&mut names, "dep_a"), row(&mut names, "dep_b")]),
        (3, vec![row(&mut names, "x_own")]),
    ]);
    // the dependency's own exports: dep's block again
    t.use_block(vec![(
        2,
        vec![row(&mut names, "dep_a"), row(&mut names, "dep_b")],
    )]);
    // y's exports: dep's block, then y's own
    t.use_block(vec![
        (2, vec![row(&mut names, "dep_a"), row(&mut names, "dep_b")]),
        (4, vec![row(&mut names, "y_own")]),
    ]);
    // exactly one block per scope: dep (2 rows), x, y — scope 2
    // mounted once, nothing else in the table
    let block_rows = |t: &TypeTable, s: u16| {
        t.blocks[s as usize]
            .as_ref()
            .unwrap_or_else(|| panic!("scope {s} never mounted"))
            .rows
            .len()
    };
    assert_eq!(block_rows(&t, 2), 2, "one block per scope");
    assert_eq!(block_rows(&t, 3), 1);
    assert_eq!(block_rows(&t, 4), 1);
    assert_eq!(
        t.blocks.iter().filter_map(|b| b.as_ref()).count(),
        5,
        "boot + own + three carried blocks, no copies"
    );
    // a structural spelling of a carried row resolves through ITS scope
    assert_eq!(t.intern(row(&mut names, "dep_b")), TypeId::pack(2, 1));
    assert_eq!(t.intern(row(&mut names, "x_own")), TypeId::pack(3, 0));
    assert_eq!(t.intern(row(&mut names, "y_own")), TypeId::pack(4, 0));
    // a miss mints into the own block
    assert_eq!(t.intern(row(&mut names, "fresh")), TypeId::pack(1, 0));
}

/// The crossing door: owned rows land at their `(scope, local)`
/// address; an anonymous row is re-minted in the receiver's own block
/// and every row placed with it is rewritten through the translation.
/// A block the receiver already holds grows only when the held rows
/// are a prefix of the arriving ones.
#[test]
fn take_in_crosses_rows_and_remints_anonymous_rows() {
    fn row(names: &mut Interner, n: &str, kind: TyKind) -> RutType {
        RutType {
            name: Name::new(names.intern(n), n),
            inst: None,
            kind,
        }
    }
    let mut names = Interner::new();
    let mut t = TypeTable::new_module(3);
    let anon_named = names.intern("?u64");
    let opt = RutType {
        name: Name::new(rut_ir::sym::OPT, "?u64"),
        inst: None,
        kind: TyKind::Opt { elem: TY_U64 },
    };
    let wrap = RutType {
        name: Name::new(names.intern("Wrap"), "Wrap"),
        inst: None,
        kind: TyKind::Struct {
            fields: vec![FieldInfo {
                name: Name::new(anon_named, "x"),
                ty: TypeId::pack(5, 1),
                vis: FieldVis::Pub,
                is_const: false,
            }],
        },
    };
    let trans = t.take_in(vec![(5, vec![wrap, opt.clone()])]);
    // the anonymous row moved into the receiver's own block
    let new_anon = TypeId::pack(3, 0);
    assert_eq!(trans.get(&TypeId::pack(5, 1)), Some(&new_anon));
    assert_eq!(t.kind(new_anon), &TyKind::Opt { elem: TY_U64 });
    // the owned row stayed at its address, its field rewritten
    let wrap = t.type_at(TypeId::pack(5, 0));
    match &wrap.kind {
        TyKind::Struct { fields } => assert_eq!(fields[0].ty, new_anon),
        _ => panic!("expected a struct row"),
    }
    // the old anonymous address is a nil shell, not a second copy
    assert_eq!(t.kind(TypeId::pack(5, 1)), &TyKind::Nil);
    // a prefix of the arriving rows appends; an equal re-mount is a no-op
    let owned =
        |names: &mut Interner, n: &str| row(names, n, TyKind::Prim(rut_ir::types::PrimTy::I32));
    t.take_in(vec![(6, vec![owned(&mut names, "a")])]);
    assert_eq!(t.blocks[6].as_ref().unwrap().rows.len(), 1);
    t.take_in(vec![(
        6,
        vec![owned(&mut names, "a"), owned(&mut names, "b")],
    )]);
    assert_eq!(t.blocks[6].as_ref().unwrap().rows.len(), 2);
    // `intern` sees the crossed anonymous row in the own block now
    assert_eq!(
        t.intern(RutType {
            name: Name::new(rut_ir::sym::OPT, "?u64"),
            inst: None,
            kind: TyKind::Opt { elem: TY_U64 },
        }),
        new_anon
    );
}
