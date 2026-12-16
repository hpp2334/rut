//! The walk's completeness pin.
//!
//! Every `TypeId`-bearing slot of a `Program` holds its OWN sentinel
//! (`0x8000_0000 + n` — scope 2048, a valid never-mounted pair), the
//! fixture is a full literal of every record, and the visited id set
//! must EQUAL the planted sentinel set — no missing site, no
//! accidental visit. The literals name every field of every record,
//! so a field added anywhere breaks this file until a sentinel is
//! planted — and then the walk must visit it or the set equality
//! fails. The op-table test pins the TWELVE carriers and that
//! `Op::map_type_ids` is the one exhaustive answer.

use std::collections::BTreeSet;

use rut_ir::ops::Op;
use rut_ir::program::{
    AsyncKind, AsyncRow, ConstVal, ExportedConst, ExportedFn, ExportedGenericFn, ExportedIface,
    ExportedInherent, ExportedMethod, ExportedType, FuncCode, IfaceDesc, IfaceMethod, InstFn,
    InstFnKind, InstTy, Linkage, ModuleExports, Program, TemplateKind, TemplateRow, TemplateStub,
    TypeSite, MARKER_NONE,
};
use rut_ir::types::{Block, FieldInfo, FieldVis, Inst, RutType, TyKind, TypeId, TypeTable, TY_I32};
use rut_ir::{Interner, Name};

/// A fresh sentinel — scope 2048 (valid, never mounted in the
/// fixture), local `n`.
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
        TypeSite::ExportsFuncs,
        TypeSite::ExportsConsts,
        TypeSite::ExportsTypeBlocks,
        TypeSite::ExportsTypeExports,
        TypeSite::ExportsFnGenerics,
        TypeSite::ExportsIfaces,
        TypeSite::ExportsInherents,
        TypeSite::Types,
        TypeSite::Ifaces,
        TypeSite::TypeImpls,
        TypeSite::AsyncRows,
        TypeSite::FrameYieldSlots,
        TypeSite::Consts,
        TypeSite::Funcs,
        TypeSite::FuncsCode,
        TypeSite::InstTypes,
        TypeSite::InstFns,
        TypeSite::Templates,
        TypeSite::TemplateStubs,
    ]
    .into_iter()
    .collect()
}

#[test]
fn the_walk_visits_every_type_id_a_program_carries() {
    let mut planted: BTreeSet<TypeId> = BTreeSet::new();
    let mut names = Interner::new();

    // the mounted block (scope 1): every id-bearing TyKind, an
    // instantiation row, and id-free rows that must visit nothing
    let mounted = vec![
        RutType {
            name: nm(&mut names, "Array"),
            inst: None,
            kind: TyKind::Array {
                elem: reg(&mut planted, 0),
            },
        },
        RutType {
            name: nm(&mut names, "Map"),
            inst: None,
            kind: TyKind::Map {
                key: reg(&mut planted, 1),
                val: reg(&mut planted, 2),
            },
        },
        RutType {
            name: nm(&mut names, "Struct"),
            inst: None,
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
            name: nm(&mut names, "Frame"),
            inst: None,
            kind: TyKind::AsyncFrame {
                fields: vec![FieldInfo {
                    name: nm(&mut names, "state"),
                    ty: reg(&mut planted, 4),
                    vis: FieldVis::Pub,
                    is_const: false,
                }],
                host: false,
            },
        },
        RutType {
            name: nm(&mut names, "Obj"),
            inst: None,
            kind: TyKind::IfaceObj {
                iface_id: 0,
                base: names.intern("Holder"),
                args: vec![reg(&mut planted, 5)],
            },
        },
        RutType {
            name: nm(&mut names, "Opt"),
            inst: None,
            kind: TyKind::Opt {
                elem: reg(&mut planted, 6),
            },
        },
        RutType {
            name: nm(&mut names, "Fn"),
            inst: None,
            kind: TyKind::Fn {
                params: vec![reg(&mut planted, 7)],
                ret: reg(&mut planted, 8),
            },
        },
        RutType {
            name: nm(&mut names, "Inst"),
            inst: Some(Inst {
                base: reg(&mut planted, 9),
                args: vec![reg(&mut planted, 10)],
            }),
            kind: TyKind::Nil,
        },
        // id-free rows: Enum, Param, Err, Prim — nothing to plant
        RutType {
            name: nm(&mut names, "Enum"),
            inst: None,
            kind: TyKind::Enum {
                members: vec![(nm(&mut names, "a"), 0)],
            },
        },
        RutType {
            name: nm(&mut names, "P"),
            inst: None,
            kind: TyKind::Param {
                name: nm(&mut names, "T"),
            },
        },
        RutType {
            name: nm(&mut names, "err"),
            inst: None,
            kind: TyKind::Err,
        },
        RutType {
            name: nm(&mut names, "i32"),
            inst: None,
            kind: TyKind::Prim(rut_ir::types::PrimTy::I32),
        },
    ];

    // the function: params/ret/regs + all TWELVE carrier ops (each its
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
        Op::WeakNew {
            dst: 0,
            src: 1,
            ty: reg(&mut planted, 42),
        },
        Op::WeakUpgrade {
            recv: 1,
            dst: 0,
            ty: reg(&mut planted, 43),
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
        Op::Mov { dst: 0, src: 1 },
    ];

    let prog = Program {
        name: "fixture".into(),
        scope: 1,
        exports: ModuleExports {
            funcs: vec![ExportedFn {
                name: nm(&mut names, "get"),
                module: "".into(),
                params: vec![reg(&mut planted, 13)],
                ret: reg(&mut planted, 14),
                local: 0,
                scope: None,
                is_async: false,
                host: None,
                type_params: 0,
                gated_origin: false,
                linkage: Linkage::Plain,
            }],
            consts: vec![ExportedConst {
                name: nm(&mut names, "K"),
                module: "".into(),
                ty: reg(&mut planted, 15),
                bits: 0,
            }],
            type_blocks: vec![(
                2,
                vec![
                    RutType {
                        name: nm(&mut names, "Wrap"),
                        inst: None,
                        kind: TyKind::Opt {
                            elem: reg(&mut planted, 11),
                        },
                    },
                    RutType {
                        name: nm(&mut names, "Cell"),
                        inst: None,
                        kind: TyKind::Struct {
                            fields: vec![FieldInfo {
                                name: nm(&mut names, "v"),
                                ty: reg(&mut planted, 12),
                                vis: FieldVis::Pub,
                                is_const: false,
                            }],
                        },
                    },
                ],
            )],
            type_exports: vec![ExportedType {
                name: nm(&mut names, "Pair"),
                module: "".into(),
                // the row's own packed pair is itself a planted sentinel
                local: 99,
                is_generic: false,
                params: vec![nm(&mut names, "T")],
                scope: Some(2048),
                owner: None,
                impls: vec![reg(&mut planted, 16)],
                gated_origin: false,
                linkage: Linkage::Plain,
            }],
            fn_generics: vec![ExportedGenericFn {
                name: nm(&mut names, "id"),
                module: "".into(),
                params: vec![nm(&mut names, "T")],
                args: vec![reg(&mut planted, 17)],
                ret: reg(&mut planted, 18),
                owner: None,
                gated_origin: false,
            }],
            ifaces: vec![ExportedIface {
                local: 0,
                name: nm(&mut names, "Holder"),
                base: names.intern("Holder"),
                args: vec![reg(&mut planted, 19)],
                generics: 0,
                methods: vec![IfaceMethod {
                    name: nm(&mut names, "get"),
                    params: vec![reg(&mut planted, 20)],
                    ret: reg(&mut planted, 21),
                    is_async: false,
                }],
            }],
            inherents: vec![ExportedInherent {
                target: reg(&mut planted, 22),
                methods: vec![ExportedMethod {
                    name: nm(&mut names, "len"),
                    params: vec![reg(&mut planted, 23)],
                    ret: reg(&mut planted, 24),
                    local: 0,
                    generics: vec![],
                    marker: MARKER_NONE,
                }],
            }],
        },
        types: TypeTable {
            blocks: vec![
                None,
                Some(Block {
                    rows: mounted,
                    seed: false,
                }),
            ],
            scope: 1,
        },
        ifaces: vec![IfaceDesc {
            name: nm(&mut names, "Holder"),
            base: names.intern("Holder"),
            args: vec![reg(&mut planted, 25)],
            generics: 0,
            methods: vec![IfaceMethod {
                name: nm(&mut names, "get"),
                params: vec![reg(&mut planted, 26)],
                ret: reg(&mut planted, 27),
                is_async: false,
            }],
        }],
        iface_slots: vec![(0, 0)],
        type_impls: vec![(reg(&mut planted, 28), 0)],
        vtables: vec![],
        disposal_impls: vec![],
        async_rows: vec![AsyncRow {
            kind: AsyncKind::Completer,
            key: vec![reg(&mut planted, 29)],
            frame_ty: reg(&mut planted, 30),
            ckpt_ty: reg(&mut planted, 31),
            fut_ty: reg(&mut planted, 32),
        }],
        frame_yield_slots: vec![(reg(&mut planted, 33), 0)],
        consts: vec![ConstVal::TypeId(reg(&mut planted, 34)), ConstVal::I64(7)],
        funcs: vec![FuncCode {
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
            host: None,
        }],
        offers: vec![("main".into(), 0)],
        inst_types: vec![InstTy {
            owner: "owner".into(),
            decl: nm(&mut names, "Pair"),
            args: vec![reg(&mut planted, 50)],
            ty: reg(&mut planted, 51),
        }],
        inst_fns: vec![
            InstFn {
                owner: "owner".into(),
                kind: InstFnKind::Free {
                    name: nm(&mut names, "pair_new"),
                    subst: vec![reg(&mut planted, 52)],
                    origins: vec![reg(&mut planted, 53)],
                },
                fid: 0,
            },
            InstFn {
                owner: "owner".into(),
                kind: InstFnKind::Method {
                    data: nm(&mut names, "Pair"),
                    name: nm(&mut names, "get"),
                    subst: vec![reg(&mut planted, 54)],
                    origins: vec![reg(&mut planted, 55)],
                },
                fid: 0,
            },
            InstFn {
                owner: "owner".into(),
                kind: InstFnKind::HostThunk {
                    name: "thunk".into(),
                },
                fid: 0,
            },
        ],
        templates: vec![TemplateRow {
            kind: TemplateKind::Free {
                name: names.intern("id"),
            },
            param_rows: vec![reg(&mut planted, 56)],
            bounds: vec![],
            fid: 0,
        }],
        template_stubs: vec![TemplateStub {
            fid: 0,
            param: reg(&mut planted, 57),
            member: names.intern("len"),
        }],
        template_first_fid: 0,
        template_end_fid: 0,
    };

    let mut visited: BTreeSet<TypeId> = BTreeSet::new();
    let mut sites: BTreeSet<TypeSite> = BTreeSet::new();
    // the two fixture ids spelled by value, not by reg(): the boot i32
    // riding `regs`, and the type_exports row's own packed pair
    // (scope 2048, local 99)
    planted.insert(TY_I32);
    planted.insert(tid(99));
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
        Op::WeakNew {
            dst: 0,
            src: 1,
            ty: tid(1),
        },
        Op::WeakUpgrade {
            recv: 1,
            dst: 0,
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
    ];
    for op in carriers {
        let label = format!("{op:?}");
        let mut seen = 0;
        let _ = op.map_type_ids(&mut |t| {
            assert_eq!(t, tid(1));
            seen += 1;
            tid(2)
        });
        assert_eq!(seen, 1, "{label} carries exactly one type id");
    }
    // id-free ops — including the brace-less unit variant — visit
    // nothing
    for op in [Op::Mov { dst: 0, src: 1 }, Op::LoopHead] {
        let label = format!("{op:?}");
        let mut seen = 0;
        let _ = op.map_type_ids(&mut |_| {
            seen += 1;
            tid(2)
        });
        assert_eq!(seen, 0, "{label} carries no type id");
    }
}
