use rut_ir::sym::{self, Interner};
use rut_ir::types::*;

/// The poison row's boot facts: the id, the kind, the name, and the
/// boot-block position (APPENDED LAST — every earlier boot id
/// must stay where it is).
#[test]
fn boot_table_carries_the_err_row_last() {
    let t = TypeTable::boot();
    assert_eq!(TY_ERR.as_bits(), 18, "next free id, after the answer rows");
    assert_eq!(
        BOOT_LEN,
        TY_ERR.as_bits() + 1,
        "the Err row is the boot block's last"
    );
    assert_eq!(t.boot_len(), BOOT_LEN);
    assert_eq!(t.kind(TY_ERR), &TyKind::Err);
    assert_eq!(t.type_at(TY_ERR).name, sym::ERR);
    assert_eq!(sym::text(sym::ERR), Some("<err>"));
    // the row appended last: the id right below is `?opaque`
    assert_eq!(t.kind(TY_OPT_OPAQUE), &TyKind::Opt { elem: TY_OPAQUE });
    // boot is block 0, mounted under the boot scope
    let block = t.blocks[0].as_ref().expect("boot block mounted");
    assert_eq!(block.rows.len() as u32, BOOT_LEN);
    assert_eq!(block.rows.len() as u32, t.boot_len());
    assert!(!block.seed);
}

/// The poison name renders through the program's own tables — the
/// row name is the vocabulary, `type_name` is the join.
#[test]
fn type_name_renders_the_err_row() {
    let p = rut_ir::program::Program {
        interner: Interner::new(),
        types: TypeTable::boot(),
        ..rut_ir::program::Program::default()
    };
    assert_eq!(p.type_name(TY_ERR), "<err>");
}

/// Every rut-ir door answers the poison row without panicking —
/// the honest degrades (no cell, the `Any` repr, never crosses).
#[test]
fn doors_answer_the_err_row() {
    let t = TypeTable::boot();
    let i = Interner::new();
    assert!(!t.is_ref(TY_ERR), "the poison type is not a cell");
    assert_eq!(t.repr_of(TY_ERR), Repr::Any);
    assert!(!t.crosses_boundary(&i, TY_ERR));
    assert_eq!(arr_elem_repr(&t, TY_ERR), Repr::Any);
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
            name: names.intern(n),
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

/// intern's dedup skips seed blocks: a recompile request's staged rows
/// resolve (the requester's ids must read during the reseed) but never
/// absorb a fresh equal row — the row mints into the own block, and
/// the link claim unifies the pair.
#[test]
fn intern_skips_seed_blocks() {
    fn row(names: &mut Interner, n: &str) -> RutType {
        RutType {
            name: names.intern(n),
            kind: TyKind::Opt { elem: TY_U64 },
        }
    }
    let mut names = Interner::new();
    let mut t = TypeTable::new_module(3);
    // the requester's staged rows land as seed blocks
    t.use_seed_rows(vec![(
        5,
        vec![row(&mut names, "req_a"), row(&mut names, "req_b")],
    )]);
    let seed = t.blocks[5].as_ref().expect("seed block mounted");
    assert!(seed.seed, "staged rows mount as seeds");
    // the seed rows resolve through this table
    assert_eq!(
        t.type_at(TypeId::pack(5, 0)).name,
        names.lookup("req_a").unwrap()
    );
    assert_eq!(
        t.type_at(TypeId::pack(5, 1)).name,
        names.lookup("req_b").unwrap()
    );
    // an equal row does NOT dedup onto the seed — it mints into the own block
    let again = t.intern(row(&mut names, "req_b"));
    assert_eq!(again, TypeId::pack(3, 0), "the seed block is skipped");
    assert_eq!(t.blocks[3].as_ref().unwrap().rows.len(), 1);
    // a NON-seed mounted block still dedups
    t.use_block(vec![(6, vec![row(&mut names, "used_a")])]);
    assert!(!t.blocks[6].as_ref().unwrap().seed);
    assert_eq!(t.intern(row(&mut names, "used_a")), TypeId::pack(6, 0));
}

/// A hole answers false: an id naming an unmounted scope (or a local
/// past its block) resolves to nothing, which is not equality.
#[test]
fn ids_resolved_eq_answers_false_on_a_hole() {
    let mut names = Interner::new();
    let mut t = TypeTable::new_module(1);
    let id = t.intern_own(RutType {
        name: names.intern("OptU64"),
        kind: TyKind::Opt { elem: TY_U64 },
    });
    assert_eq!(id, TypeId::pack(1, 0));
    // the same spelling resolves to itself
    assert!(t.ids_resolved_eq(id, TypeId::pack(1, 0)));
    // an unmounted scope
    assert!(!t.ids_resolved_eq(id, TypeId::pack(9, 0)));
    // a local past the block
    assert!(!t.ids_resolved_eq(id, TypeId::pack(1, 7)));
    // the boot row is a different structure entirely
    assert!(!t.ids_resolved_eq(id, TY_STR));
}
