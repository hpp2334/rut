//! The structural ledger canon pins: boot rows by local, declared rows by
//! `(scope, decl name)`, instantiation mirrors by `(base decl, args)`,
//! structural family rows by `(tag, parts)`, and placeholders by their
//! parameter id.

use rut_ir::program::{canon, Canon, InstKey};
use rut_ir::types::{Inst, RutType, TyKind, TypeTable, TY_I32};
use rut_ir::{sym, Name};

fn row(name: Name, kind: TyKind) -> RutType {
    RutType {
        name,
        inst: None,
        kind,
    }
}

#[test]
fn canon_reads_the_structural_identity_of_every_row_kind() {
    let mut names = rut_ir::Interner::new();
    let point = names.intern("Point");
    let point_name = Name::new(point, "Point");
    let mut types = TypeTable::new_module(1);
    let decl = types.intern(row(point_name.clone(), TyKind::Struct { fields: vec![] }));
    assert_eq!(canon(&types, decl), Canon::Decl(1, point));
    assert_eq!(canon(&types, TY_I32), Canon::Boot(7));

    let point_i32 = Name::new(point, "Point<i32>");
    let inst = types.intern(RutType {
        name: point_i32,
        inst: Some(Inst {
            base: decl,
            args: vec![TY_I32],
        }),
        kind: TyKind::Struct { fields: vec![] },
    });
    assert_eq!(
        canon(&types, inst),
        Canon::Inst(1, point, vec![Canon::Boot(7)])
    );

    let tuple = Name::new(sym::TUPLE, "(i32, i32)");
    let tuple_ty = types.intern(row(
        tuple,
        TyKind::Struct {
            fields: vec![
                rut_ir::types::FieldInfo {
                    name: Name::new(sym::TUPLE, "0"),
                    ty: TY_I32,
                    vis: rut_ir::types::FieldVis::Pub,
                    is_const: false,
                },
                rut_ir::types::FieldInfo {
                    name: Name::new(sym::TUPLE, "1"),
                    ty: TY_I32,
                    vis: rut_ir::types::FieldVis::Pub,
                    is_const: false,
                },
            ],
        },
    ));
    assert_eq!(
        canon(&types, tuple_ty),
        Canon::Fam(sym::TUPLE, vec![Canon::Boot(7), Canon::Boot(7)])
    );

    let param = names.intern("T");
    let param_ty = types.intern(row(
        Name::new(param, "#T"),
        TyKind::Param {
            name: Name::new(param, "T"),
        },
    ));
    assert_eq!(canon(&types, param_ty), Canon::Param(param));
}

#[test]
fn push_is_fresh_and_intern_dedups_on_the_structural_key() {
    let mut types = TypeTable::new_module(1);
    let name = Name::new(sym::TUPLE, "(i32)");
    let one = types.intern(row(
        name.clone(),
        TyKind::Struct {
            fields: vec![rut_ir::types::FieldInfo {
                name: Name::new(sym::TUPLE, "0"),
                ty: TY_I32,
                vis: rut_ir::types::FieldVis::Pub,
                is_const: false,
            }],
        },
    ));
    let again = types.intern(row(
        name.clone(),
        TyKind::Struct {
            fields: vec![rut_ir::types::FieldInfo {
                name: Name::new(sym::TUPLE, "0"),
                ty: TY_I32,
                vis: rut_ir::types::FieldVis::Pub,
                is_const: false,
            }],
        },
    ));
    assert_eq!(one, again);
    let fresh = types.push(row(
        name,
        TyKind::Struct {
            fields: vec![rut_ir::types::FieldInfo {
                name: Name::new(sym::TUPLE, "0"),
                ty: TY_I32,
                vis: rut_ir::types::FieldVis::Pub,
                is_const: false,
            }],
        },
    ));
    assert_ne!(fresh, one);
}

#[test]
fn inst_key_carries_the_structural_key_parts() {
    let key = InstKey {
        owner: "pkg".into(),
        decl: rut_ir::Interner::new().intern("Point"),
        args: vec![Canon::Boot(7)],
        methods: vec![],
        is_fn: false,
    };
    assert_eq!(key.owner.as_ref(), "pkg");
}
