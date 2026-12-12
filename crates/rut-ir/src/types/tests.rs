//! The types' tests — the pure-move pin.

use super::*;
use crate::id::pack;
use crate::sym::{self, Interner};

/// The poison row's boot facts: the id, the kind, the name, and the
/// dense-prefix position (APPENDED LAST — every earlier boot id
/// must stay where it is).
#[test]
fn boot_table_carries_the_err_row_last() {
    let t = TypeTable::boot();
    assert_eq!(TY_ERR, 18, "next free id, after the answer rows");
    assert_eq!(
        t.boot_len,
        TY_ERR + 1,
        "the Err row is the boot prefix's last"
    );
    assert_eq!(t.kind(TY_ERR), &TyKind::Err);
    assert_eq!(t.type_at(TY_ERR).name, sym::ERR);
    assert_eq!(sym::text(sym::ERR), Some("<err>"));
    // the row appended last: the id right below is `?opaque`
    assert_eq!(t.kind(TY_OPT_OPAQUE), &TyKind::Opt { elem: TY_OPAQUE });
}

/// The poison name renders through the program's own tables — the
/// row name is the vocabulary, `type_name` is the join.
#[test]
fn type_name_renders_the_err_row() {
    let p = crate::program::Program {
        interner: Interner::new(),
        types: TypeTable::boot(),
        ..crate::program::Program::default()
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

/// One block per scope: a surface that re-ships a dependency's
/// block never displaces the copy an earlier surface registered.
/// Three registrations of scope 2 used to leave two stale copies in
/// the table, and the middle one — sitting right above scope 3's
/// own block — still read as "registered" through scope 3's base,
/// so a structural spelling of one of its rows came back spelled
/// through scope 3 (`id_for` attributes a dense row to the greatest
/// registered base below it). Link maps such an id past scope 3's
/// real block.
#[test]
fn use_block_registers_one_block_per_scope() {
    fn row(names: &mut Interner, n: &str) -> RutType {
        RutType {
            name: names.intern(n),
            kind: TyKind::Opt { elem: TY_U64 },
        }
    }
    let mut names = Interner::new();
    let mut t = TypeTable::boot_scoped(1);
    // surface x: dep's block, then x's own
    t.use_block(
        vec![
            row(&mut names, "dep_a"),
            row(&mut names, "dep_b"),
            row(&mut names, "x_own"),
        ],
        &[(2, 0), (3, 2)],
    );
    // the dependency's own surface: dep's block again
    t.use_block(
        vec![row(&mut names, "dep_a"), row(&mut names, "dep_b")],
        &[(2, 0)],
    );
    // surface y: dep's block, then y's own
    t.use_block(
        vec![
            row(&mut names, "dep_a"),
            row(&mut names, "dep_b"),
            row(&mut names, "y_own"),
        ],
        &[(2, 0), (4, 2)],
    );
    let boot = t.boot_len as usize;
    // exactly one copy of each block: dep (2 rows), x, y — nothing else
    assert_eq!(t.types.len(), boot + 4, "one block per scope");
    // a structural spelling of a carried row resolves through ITS scope
    assert_eq!(t.intern(row(&mut names, "dep_b")), pack(2, 1));
    assert_eq!(t.intern(row(&mut names, "x_own")), pack(3, 0));
    assert_eq!(t.intern(row(&mut names, "y_own")), pack(4, 0));
}
