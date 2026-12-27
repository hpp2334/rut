//! The walk's completeness pin.
//!
//! Every `TypeId`-bearing slot of a `Program` holds its OWN sentinel
//! (`0x8000_0000 + n` — a valid never-minted index), the fixture is a
//! full literal of every record, and the visited id set must EQUAL
//! the planted sentinel set — no missing site, no accidental visit.
//! The literals name every field of every record, so a field added
//! anywhere breaks this file until a sentinel is planted — and then
//! the walk must visit it or the set equality fails. The op-table
//! test pins the carriers and that `Op::map_type_ids` is the one
//! exhaustive answer.

use std::collections::BTreeSet;

use rut_ir::ops::Op;
use rut_ir::program::{
    ConstVal, Func, FuncCode, HostBindingId, HostFuncCode, IfaceDesc, IfaceMethod, Program,
    TypeSite,
};
use rut_ir::types::{FieldInfo, FieldVis, RutType, TyKind, TypeId, TypeTable, TY_I32};
use rut_ir::{Interner, Name};

/// A fresh sentinel — an index far past the fixture table's rows
/// (valid bits, never minted here).
fn tid(n: u32) -> TypeId {
    TypeId::from_bits(0x8000_0000 + n)
}

/// Plant a sentinel: register it and hand it back.
fn reg(planted: &mut BTreeSet<TypeId>, n: u32) -> TypeId {
    let t = tid(n);
    assert!(planted.insert(t), "sentinel {n} planted twice");
    t
}

/// A fresh `Name` off the shared test interner.
fn nm(names: &mut Interner, s: &str) -> Name {
    Name::new(names.intern(s), s)
}

fn all_sites() -> BTreeSet<TypeSite> {
    [
        TypeSite::Types,
        TypeSite::Ifaces,
        TypeSite::TypeImpls,
        TypeSite::Consts,
        TypeSite::Funcs,
        TypeSite::FuncsCode,
    ]
    .into_iter()
    .collect()
}

#[test]
fn the_walk_visits_every_type_id_a_program_carries() {
    let mut planted: BTreeSet<TypeId> = BTreeSet::new();
    let mut names = Interner::new();

    // the table's rows: every id-bearing TyKind, an instantiation row,
    // and id-free rows that must visit nothing
    let rows = vec![
        RutType {
            name: nm(&mut names, "Array"),
            kind: TyKind::Array {
                elem: reg(&mut planted, 0),
            },
        },
        RutType {
            name: nm(&mut names, "Map"),
            kind: TyKind::Map {
                key: reg(&mut planted, 1),
                val: reg(&mut planted, 2),
            },
        },
        RutType {
            name: nm(&mut names, "Struct"),
            kind: TyKind::Struct {
                fields: vec![FieldInfo {
                    name: nm(&mut names, "x"),
                    ty: reg(&mut planted, 3),
                    vis: FieldVis::Pub,
                    is_const: false,
                }],
            },
        },
        RutType {
            name: nm(&mut names, "Future"),
            kind: TyKind::Future {
                elem: reg(&mut planted, 4),
            },
        },
        RutType {
            name: nm(&mut names, "Obj"),
            kind: TyKind::IfaceObj {
                iface_id: 0,
                base: nm(&mut names, "Holder"),
                args: vec![reg(&mut planted, 5)],
            },
        },
        RutType {
            name: nm(&mut names, "Opt"),
            kind: TyKind::Opt {
                elem: reg(&mut planted, 6),
            },
        },
        RutType {
            name: nm(&mut names, "Fn"),
            kind: TyKind::Fn {
                params: vec![reg(&mut planted, 7)],
                ret: reg(&mut planted, 8),
            },
        },
        RutType {
            name: nm(&mut names, "Inst"),
            kind: TyKind::Nil,
        },
        // id-free rows: Enum, Param, Err, Prim — nothing to plant
        RutType {
            name: nm(&mut names, "Enum"),
            kind: TyKind::Enum {
                members: vec![(nm(&mut names, "a"), 0)],
            },
        },
        RutType {
            name: nm(&mut names, "P"),
            kind: TyKind::Param {
                name: nm(&mut names, "T"),
            },
        },
        RutType {
            name: nm(&mut names, "err"),
            kind: TyKind::Err,
        },
        RutType {
            name: nm(&mut names, "i32"),
            kind: TyKind::Prim(rut_ir::types::PrimTy::I32),
        },
    ];

    // the function: params/ret/regs + all carrier ops (each its
    // own sentinel) and one id-free op
    let code = vec![
        Op::NewCell {
            dst: 0,
            ty: reg(&mut planted, 38),
        },
        Op::MakeRecord {
            dst: 0,
            ty: reg(&mut planted, 39),
            argv_off: 0,
            argc: 0,
        },
        Op::Own {
            dst: 0,
            src: 1,
            ty: reg(&mut planted, 40),
        },
        Op::MakeOpt {
            dst: 0,
            src: 1,
            ty: reg(&mut planted, 41),
        },
        Op::DecodeUtf8 {
            dst: 0,
            src: 1,
            ty: reg(&mut planted, 44),
        },
        Op::ArrNew {
            dst: 0,
            ty: reg(&mut planted, 45),
            len: 1,
        },
        Op::ArrLit {
            dst: 0,
            ty: reg(&mut planted, 46),
            argv_off: 0,
            argc: 0,
        },
        Op::EnumNew {
            dst: 0,
            ty: reg(&mut planted, 47),
            member: 0,
        },
        Op::Unbox {
            dst: 0,
            box_: 1,
            ty: reg(&mut planted, 48),
        },
        Op::Box {
            dst: 0,
            val: 1,
            ty: reg(&mut planted, 49),
        },
        Op::Holds {
            dst: 0,
            obj: 1,
            ty: reg(&mut planted, 58),
        },
        Op::Mov { dst: 0, src: 1 },
    ];

    let prog = Program {
        name: "fixture".into(),
        types: TypeTable { rows },
        ifaces: vec![IfaceDesc {
            name: nm(&mut names, "Holder"),
            base: nm(&mut names, "Holder"),
            args: vec![reg(&mut planted, 25)],
            generics: 0,
            methods: vec![IfaceMethod {
                name: nm(&mut names, "get"),
                params: vec![reg(&mut planted, 26)],
                ret: reg(&mut planted, 27),
            }],
        }],
        iface_slots: vec![(0, 0)],
        type_impls: vec![(reg(&mut planted, 28), 0)],
        vtables: vec![],
        disposal_impls: vec![],
        type_repr: vec![],
        ref_regs: vec![],
        data_ref_fields: vec![],
        op_tags: vec![],
        consts: vec![ConstVal::TypeId(reg(&mut planted, 34)), ConstVal::I64(7)],
        funcs: vec![
            Func::Rut(FuncCode {
                name: "main".into(),
                params: vec![reg(&mut planted, 35)],
                ret: reg(&mut planted, 36),
                n_captures: 0,
                regs: vec![reg(&mut planted, 37), TY_I32],
                argv: vec![],
                labels: vec![],
                code,
                spans: vec![],
                pos: vec![],
            }),
            Func::Host(HostFuncCode {
                binding: HostBindingId::from_bits(0),
                label: "host".into(),
                params: vec![reg(&mut planted, 60)],
                ret: reg(&mut planted, 61),
            }),
        ],
        offers: vec![("main".into(), 0)],
    };

    let mut visited: BTreeSet<TypeId> = BTreeSet::new();
    let mut sites: BTreeSet<TypeSite> = BTreeSet::new();
    // the one fixture id spelled by value, not by reg(): the boot i32
    // riding `regs`
    planted.insert(TY_I32);
    prog.for_each_type_id(&mut |site, id| {
        sites.insert(site);
        visited.insert(id);
    });
    assert_eq!(
        visited, planted,
        "the walk visits every planted type id and nothing else"
    );
    assert_eq!(sites, all_sites(), "every site family is reachable");
}

#[test]
fn an_id_free_program_visits_nothing() {
    let mut n = 0;
    Program::default().for_each_type_id(&mut |_, _| {
        n += 1;
    });
    assert_eq!(n, 0);
}

/// The ids proof answers the first carried id that names no row, and
/// `None` over a settled program.
#[test]
fn unsettled_id_answers_the_first_id_that_names_no_row() {
    // a settled program: every id rides the boot table
    let settled = Program {
        name: "settled".into(),
        types: TypeTable::boot(),
        consts: vec![ConstVal::TypeId(rut_ir::types::TY_I64)],
        funcs: vec![Func::Rut(FuncCode {
            name: "main".into(),
            params: vec![rut_ir::types::TY_I32],
            ret: rut_ir::types::TY_I64,
            n_captures: 0,
            regs: vec![],
            argv: vec![],
            labels: vec![],
            code: vec![Op::NewCell {
                dst: 0,
                ty: rut_ir::types::TY_STR,
            }],
            spans: vec![],
            pos: vec![],
        })],
        ..Program::default()
    };
    assert_eq!(settled.unsettled_id(), None, "every id names a row");

    // one unsettled id in the consts — the first carried answer
    let mut torn = settled.clone();
    torn.consts = vec![ConstVal::TypeId(tid(7))];
    assert_eq!(
        torn.unsettled_id(),
        Some((TypeSite::Consts, tid(7))),
        "the first visited id with no row, named by its site"
    );

    // an unsettled id in an op operand is visited too
    let mut torn_code = settled;
    let Func::Rut(fc) = &mut torn_code.funcs[0] else {
        unreachable!("the fixture body is a rut row")
    };
    fc.code = vec![Op::Box {
        dst: 0,
        val: 1,
        ty: tid(9),
    }];
    assert_eq!(
        torn_code.unsettled_id(),
        Some((TypeSite::FuncsCode, tid(9)))
    );
}

#[test]
fn the_op_table_is_the_one_answer() {
    let carriers = [
        Op::NewCell { dst: 0, ty: tid(1) },
        Op::MakeRecord {
            dst: 0,
            ty: tid(1),
            argv_off: 0,
            argc: 0,
        },
        Op::Own {
            dst: 0,
            src: 1,
            ty: tid(1),
        },
        Op::MakeOpt {
            dst: 0,
            src: 1,
            ty: tid(1),
        },
        Op::DecodeUtf8 {
            dst: 0,
            src: 1,
            ty: tid(1),
        },
        Op::ArrNew {
            dst: 0,
            ty: tid(1),
            len: 1,
        },
        Op::ArrLit {
            dst: 0,
            ty: tid(1),
            argv_off: 0,
            argc: 0,
        },
        Op::EnumNew {
            dst: 0,
            ty: tid(1),
            member: 0,
        },
        Op::Unbox {
            dst: 0,
            box_: 1,
            ty: tid(1),
        },
        Op::Box {
            dst: 0,
            val: 1,
            ty: tid(1),
        },
        Op::Holds {
            dst: 0,
            obj: 1,
            ty: tid(1),
        },
    ];
    for mut op in carriers {
        let label = format!("{op:?}");
        let mut seen = 0;
        op.map_type_ids(&mut |t| {
            assert_eq!(t, tid(1));
            seen += 1;
            tid(2)
        });
        assert_eq!(seen, 1, "{label} carries exactly one type id");
    }
    // id-free ops — including the brace-less unit variant — visit
    // nothing
    for mut op in [Op::Mov { dst: 0, src: 1 }, Op::LoopHead] {
        let label = format!("{op:?}");
        let mut seen = 0;
        op.map_type_ids(&mut |_| {
            seen += 1;
            tid(2)
        });
        assert_eq!(seen, 0, "{label} carries no type id");
    }
}

#[test]
fn unsettled_ref_sees_host_params_and_ret() {
    let host = |params: Vec<TypeId>, ret: TypeId| Program {
        types: TypeTable::boot(),
        funcs: vec![Func::Host(HostFuncCode {
            binding: HostBindingId::from_bits(0),
            label: "test:host".into(),
            params,
            ret,
        })],
        ..Program::default()
    };
    let bad_param = tid(60);
    let u = host(vec![bad_param], rut_ir::types::TY_NIL)
        .unsettled_ref()
        .expect("a host param naming no type row is unsettled");
    assert_eq!(u.kind, "type");
    assert_eq!(u.site, "funcs");
    assert_eq!(u.id, bad_param.as_bits());

    let bad_ret = tid(61);
    let u = host(vec![], bad_ret)
        .unsettled_ref()
        .expect("a host return naming no type row is unsettled");
    assert_eq!(u.kind, "type");
    assert_eq!(u.site, "funcs");
    assert_eq!(u.id, bad_ret.as_bits());

    assert!(
        host(vec![rut_ir::types::TY_I32], rut_ir::types::TY_NIL)
            .unsettled_ref()
            .is_none(),
        "a settled host row is clean"
    );
}
