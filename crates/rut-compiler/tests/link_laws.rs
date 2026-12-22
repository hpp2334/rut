use rut_compiler::Linker;
use rut_ir::ops::Op;
use rut_ir::program::{ConstVal, FuncCode, IfaceDesc, IfaceMethod, Program};
use rut_ir::sym;
use rut_ir::types::{
    FieldInfo, FieldVis, RutType, TyKind, TypeId, TypeTable, TY_I32, TY_I64, TY_NIL,
};
use rut_ir::Interner;

/// One module on the SHARED session table (`names`) — the R3
/// fixture shape: every unit's ids come from one interner, the
/// link stamps it into the merged record.
fn module(name: &str, scope: rut_ir::ScopeId, with_point: bool, names: &mut Interner) -> Program {
    let mut p = Program {
        name: name.to_string(),
        scope,
        types: TypeTable::new_module(scope),
        ..Program::default()
    };
    if with_point {
        let pid = p.types.intern_own(RutType {
            name: rut_ir::Name::new(names.intern("Point"), "Point"),
            inst: None,
            kind: TyKind::Struct {
                fields: vec![FieldInfo {
                    name: rut_ir::Name::new(names.intern("x"), "x"),
                    ty: TY_I32,
                    vis: FieldVis::Pub,
                    is_const: false,
                }],
            },
        });
        p.consts.push(ConstVal::TypeId(pid));
    }
    p.funcs.push(FuncCode {
        name: "main".into(),
        params: vec![],
        ret: TY_I32,
        n_captures: 0,
        regs: vec![TY_I32],
        argv: vec![],
        labels: vec![],
        code: vec![Op::Const { dst: 0, k: 0 }, Op::Ret { val: Some(0) }],
        spans: vec![],
        pos: vec![],
        host: None,
    });
    p.offers.push(("main".into(), 0));
    // the dispatch tables ride the blocks (one row per mounted type)
    p.vtables = p
        .types
        .blocks
        .iter()
        .map(|b| vec![Vec::new(); b.as_ref().map_or(0, |b| b.rows.len())])
        .collect();
    p.disposal_impls = p
        .types
        .blocks
        .iter()
        .map(|b| vec![None; b.as_ref().map_or(0, |b| b.rows.len())])
        .collect();
    p
}

/// Plant a frame-yield row the way a unit's table carries it: the
/// scope's rows grow to the type's local with `None`, the frame's
/// own row takes the slot.
fn set_yield(p: &mut Program, ty: TypeId, slot: u32) {
    let (s, l) = (ty.scope_id() as usize, ty.local_id() as usize);
    while p.yield_slot.len() <= s {
        p.yield_slot.push(Vec::new());
    }
    while p.yield_slot[s].len() <= l {
        p.yield_slot[s].push(None);
    }
    p.yield_slot[s][l] = Some(slot);
}

#[test]
fn links_and_mounts_types_and_funcs() {
    let mut names = Interner::new();
    let a = module("a", 1, true, &mut names);
    let b = module("b", 2, true, &mut names);
    let out = Linker::link(vec![a, b]).expect("link");

    // each unit's own block mounted under its scope — the pairs ARE
    // the linked ids, nothing appended or rebased
    let pa = TypeId::pack(1, 0);
    let pb = TypeId::pack(2, 0);
    assert_eq!(out.type_name(pa), "Point");
    assert_eq!(out.type_name(pb), "Point");
    assert_eq!(out.types.blocks.len(), 3, "boot + the two units");
    // type_id consts ride the pairs: a's Point -> (1, 0), b's -> (2, 0)
    assert_eq!(out.consts[0], ConstVal::TypeId(pa));
    assert_eq!(out.consts[1], ConstVal::TypeId(pb));
    // func/const ids offset per module
    assert_eq!(out.funcs.len(), 2);
    assert_eq!(out.offers, vec![("main".into(), 0), ("main".into(), 1)]);
    assert_eq!(out.funcs[1].code[0], Op::Const { dst: 0, k: 1 });
    // boot block is not duplicated
    assert_eq!(out.type_name(TY_I32), "i32");
    // one session, one interner: both Points resolve, and each
    // module's "x" field name is one shared symbol (the same id)
    let fields = match &out.types.type_at(pa).kind {
        TyKind::Struct { fields } => fields.clone(),
        _ => panic!("expected a record"),
    };
    assert_eq!(fields[0].name.text.as_ref(), "x");
}

#[test]
fn duplicate_module_is_an_error() {
    let mut names = Interner::new();
    let err = Linker::link(vec![
        module("a", 1, false, &mut names),
        module("a", 1, false, &mut names),
    ])
    .unwrap_err();
    assert!(err.to_string().contains("duplicate module `a`"), "{err}");
}

/// A scope re-emitted with different rows is a link error — the
/// one-block-per-scope law's loud arm (here: two units claiming one
/// scope with different own rows; an agreeing re-emission mounts
/// once, silently).
#[test]
fn a_scope_re_emitted_with_different_rows_is_an_error() {
    let mut names = Interner::new();
    let a = module("a", 3, true, &mut names);
    let mut b = module("b", 3, false, &mut names);
    // b claims the same scope with a different own row
    b.types.intern_own(RutType {
        name: rut_ir::Name::new(names.intern("Other"), "Other"),
        inst: None,
        kind: TyKind::Nil,
    });
    let err = Linker::link(vec![a, b]).unwrap_err();
    assert!(
        err.to_string()
            .contains("scope 3 re-emitted with different rows"),
        "{err}"
    );
}

/// A module carrying one trait `Shape` (1 method) and naming it from
/// an op. `slot` is a module-local id; both copies declare the
/// "same" trait, so link must dedup them into ONE global trait.
fn trait_module(name: &str, names: &mut Interner) -> Program {
    let mut p = Program {
        name: name.to_string(),
        types: TypeTable::boot(),
        ..Program::default()
    };
    let shape = names.intern("Shape");
    p.ifaces.push(IfaceDesc {
        name: rut_ir::Name::new(shape, "Shape"),
        base: shape,
        args: vec![],
        generics: 0,
        methods: vec![IfaceMethod {
            name: rut_ir::Name::new(names.intern("area"), "area"),
            params: vec![],
            ret: TY_I32,
            is_async: false,
        }],
    });
    p.iface_slots.push((0, 0));
    p.funcs.push(FuncCode {
        name: "main".into(),
        params: vec![],
        ret: TY_I32,
        n_captures: 0,
        regs: vec![TY_I32],
        argv: vec![],
        labels: vec![],
        code: vec![
            Op::CallI {
                slot: 0,
                argv_off: 0,
                argc: 0,
                dst: 0,
            },
            Op::Ret { val: Some(0) },
        ],
        spans: vec![],
        pos: vec![],
        host: None,
    });
    p.offers.push(("main".into(), 0));
    p
}

#[test]
fn same_iface_across_modules_merges_into_one_global_iface() {
    // a: declares the interface; b: binds it as an foreign (its own
    // copy of the descriptor) and calls through a slot
    let mut names = Interner::new();
    let a = trait_module("a", &mut names);
    let b = trait_module("b", &mut names);
    let out = Linker::link(vec![a, b]).expect("link");
    assert_eq!(out.ifaces.len(), 1, "one global Shape");
    assert_eq!(out.iface_slots, vec![(0, 0)], "one global slot");
    for f in &out.funcs {
        assert!(
            f.code.iter().all(|op| match op {
                Op::CallI { slot, .. } => *slot == 0,
                _ => true,
            }),
            "slots land on the global interface: {f:?}"
        );
    }
}

/// Two modules minting the same `(kind, key)` weave merge to ONE
/// row — the first writer's (the blocks' rule). A module's ids ARE
/// the linked ids (the no-rebase law), so the row rides verbatim;
/// the yield-slot table dedups by frame type the same way and the
/// cx is the first `Some`. The slot itself re-lays: it indexes the
/// module's own iface enumeration, the vocabulary every vtable fill
/// remaps through.
#[test]
fn async_rows_merge_first_writer_wins() {
    let mut names = Interner::new();
    let mut a = module("a", 1, false, &mut names);
    let mut b = module("b", 2, false, &mut names);
    // one iface per unit (distinct names): b's local slot 0 is its
    // own iface, which lands on GLOBAL slot 1
    for (p, name) in [(&mut a, "A1"), (&mut b, "B1")] {
        let base = names.intern(name);
        p.ifaces.push(IfaceDesc {
            name: rut_ir::Name::new(base, name),
            base,
            args: vec![],
            generics: 0,
            methods: vec![IfaceMethod {
                name: rut_ir::Name::new(names.intern("m"), "m"),
                params: vec![],
                ret: TY_I32,
                is_async: false,
            }],
        });
        p.iface_slots.push((0, 0));
    }
    let row = rut_ir::program::AsyncRow {
        kind: rut_ir::program::AsyncKind::Select2,
        key: vec![TY_I32, TY_I32],
        frame_ty: TypeId::pack(1, 3),
        ckpt_ty: TypeId::pack(0, 4),
        fut_ty: TypeId::pack(1, 5),
    };
    a.async_rows.push(row.clone());
    // b's copy re-derives the same weave (a different frame pair) —
    // dropped for the first writer's row
    b.async_rows.push(rut_ir::program::AsyncRow {
        frame_ty: TypeId::pack(2, 3),
        ..row.clone()
    });
    // the dedup entry: one row per module for one frame type — the
    // first writer wins (link order is `a`, `b`)
    set_yield(&mut a, TypeId::pack(1, 3), 2);
    set_yield(&mut b, TypeId::pack(1, 3), 7);
    // the re-lay entry: b's local slot 0 aims at its own iface —
    // global slot 1 after the enumeration
    set_yield(&mut b, TypeId::pack(2, 9), 0);
    let out = Linker::link(vec![a, b]).expect("link");
    assert_eq!(
        out.async_rows.len(),
        1,
        "one row for the shared (kind, key)"
    );
    assert_eq!(out.async_rows[0], row, "the first writer's row");
    assert_eq!(
        out.yield_slot[1][3],
        Some(2),
        "the first writer's slot wins"
    );
    assert_eq!(
        out.yield_slot[2][9],
        Some(1),
        "the slot re-lays through the global iface enumeration"
    );
}

/// A unit that spells ONE instantiation (`Pair<i32>`, owned by
/// `owner`) in its own block and references that pair from EVERY row
/// family a program carries.
fn speller(name: &str, scope: rut_ir::ScopeId, names: &mut Interner) -> (Program, TypeId) {
    use rut_ir::program::{
        AsyncKind, AsyncRow, ExportedConst, ExportedFn, ExportedGenericFn, ExportedIface,
        ExportedInherent, ExportedMethod, ExportedType, InstFn, InstFnKind, InstTy, Linkage,
        MARKER_NONE,
    };
    let mut p = module(name, scope, false, names);
    let pair = rut_ir::Name::new(names.intern("Pair"), "Pair");
    let mir = p.types.intern_own(RutType {
        name: pair.clone(),
        inst: None,
        kind: TyKind::Struct { fields: Vec::new() },
    });
    let frame = p.types.intern_own(RutType {
        name: rut_ir::Name::new(names.intern("#frame@completer"), "#frame@completer"),
        inst: None,
        kind: TyKind::Struct { fields: Vec::new() },
    });
    let ckpt = p.types.intern_own(RutType {
        name: rut_ir::Name::new(names.intern("#ckpt@completer"), "#ckpt@completer"),
        inst: None,
        kind: TyKind::Enum {
            members: Vec::new(),
        },
    });
    let holder = names.intern("Holder");
    p.ifaces.push(IfaceDesc {
        name: rut_ir::Name::new(holder, "Holder"),
        base: holder,
        args: vec![],
        generics: 0,
        methods: vec![IfaceMethod {
            name: rut_ir::Name::new(names.intern("m"), "m"),
            params: vec![],
            ret: TY_I32,
            is_async: false,
        }],
    });
    p.iface_slots.push((0, 0));
    // a dedicated inst fn (fid 1) so the claim pass never touches `main`
    let mut f = p.funcs[0].clone();
    f.name = "pair_new".into();
    f.params = vec![mir];
    f.ret = mir;
    f.regs = vec![TY_I32, mir];
    f.code = vec![Op::NewCell { dst: 1, ty: mir }, Op::Ret { val: None }];
    p.funcs.push(f);
    p.consts.push(ConstVal::TypeId(mir));
    p.inst_types.push(InstTy {
        owner: "owner".into(),
        decl: pair,
        args: vec![TY_I32],
        ty: mir,
    });
    p.inst_fns.push(InstFn {
        owner: "owner".into(),
        kind: InstFnKind::Free {
            name: rut_ir::Name::new(names.intern("pair_new"), "pair_new"),
            subst: vec![mir],
            origins: vec![TY_I32],
        },
        fid: 1,
    });
    p.async_rows.push(AsyncRow {
        kind: AsyncKind::Completer,
        key: vec![mir],
        frame_ty: frame,
        ckpt_ty: ckpt,
        fut_ty: mir,
    });
    set_yield(&mut p, mir, 0);
    let plain = Linkage::Plain;
    p.exports.funcs.push(ExportedFn {
        name: rut_ir::Name::new(names.intern("get"), "get"),
        module: Box::default(),
        params: vec![mir],
        ret: mir,
        local: 1,
        scope: None,
        is_async: false,
        host: None,
        type_params: 0,
        gated: None,
        linkage: plain,
    });
    p.exports.consts.push(ExportedConst {
        name: rut_ir::Name::new(names.intern("K"), "K"),
        module: Box::default(),
        ty: mir,
        bits: 0,
    });
    p.exports.type_blocks.push((
        scope,
        vec![
            RutType {
                name: rut_ir::Name::new(names.intern("Wrap"), "Wrap"),
                inst: None,
                kind: TyKind::Opt { elem: mir },
            },
            RutType {
                name: rut_ir::Name::new(names.intern("Rebind"), "Rebind"),
                inst: Some(rut_ir::types::Inst {
                    base: mir,
                    args: vec![mir, TY_I32],
                }),
                kind: TyKind::Struct { fields: Vec::new() },
            },
        ],
    ));
    p.exports.type_exports.push(ExportedType {
        name: rut_ir::Name::new(names.intern("Pair"), "Pair"),
        module: Box::default(),
        local: mir.local_id(),
        is_generic: false,
        params: vec![],
        scope: None,
        owner: None,
        impls: vec![mir],
        gated: None,
        linkage: plain,
    });
    p.exports.fn_generics.push(ExportedGenericFn {
        name: rut_ir::Name::new(names.intern("id"), "id"),
        module: Box::default(),
        params: vec![],
        args: vec![mir],
        ret: mir,
        owner: None,
        gated: None,
    });
    p.exports.ifaces.push(ExportedIface {
        local: 0,
        name: rut_ir::Name::new(holder, "Holder"),
        base: holder,
        args: vec![],
        generics: 0,
        methods: vec![IfaceMethod {
            name: rut_ir::Name::new(names.intern("get"), "get"),
            params: vec![mir],
            ret: mir,
            is_async: false,
        }],
    });
    p.exports.inherents.push(ExportedInherent {
        target: mir,
        methods: vec![ExportedMethod {
            name: rut_ir::Name::new(names.intern("len"), "len"),
            params: vec![mir],
            ret: TY_I32,
            local: 1,
            generics: vec![],
            marker: MARKER_NONE,
        }],
    });
    (p, mir)
}

/// Two units spell ONE instantiation; link's claim keeps the first
/// unit's row. Every row the OTHER unit ships — the registry, the
/// consts, the functions, both ledgers and every export row — names
/// the claim, whichever unit wins (link both orders). The walk is the
/// proof: no dead pair survives anywhere (the claim-is-total law).
#[test]
fn every_row_family_rides_the_claim_whichever_unit_wins() {
    use rut_ir::program::InstFnKind;
    for consumer_first in [false, true] {
        let mut names = Interner::new();
        let (owner, po) = speller("owner", 1, &mut names);
        let (consumer, pc) = speller("consumer", 2, &mut names);
        let (modules, live, dead) = if consumer_first {
            (vec![consumer, owner], pc, po)
        } else {
            (vec![owner, consumer], po, pc)
        };
        let out = Linker::link(modules).expect("link");
        let mut dead_sites: Vec<rut_ir::program::TypeSite> = Vec::new();
        out.for_each_type_id(&mut |site, id| {
            if id == dead {
                dead_sites.push(site);
            }
        });
        assert!(
            dead_sites.is_empty(),
            "a dead pair survived at {dead_sites:?}"
        );
        // positive: every planted family names the claim
        assert_eq!(out.async_rows.len(), 1, "one weave once the keys are live");
        assert_eq!(out.async_rows[0].key, vec![live]);
        assert_eq!(out.async_rows[0].fut_ty, live);
        assert_eq!(
            out.yield_slot[live.scope_id() as usize][live.local_id() as usize],
            Some(0),
            "the yield row rides the claim like every other family"
        );
        assert_eq!(
            out.yield_slot
                .iter()
                .flat_map(|rows| rows.iter())
                .filter(|slot| slot.is_some())
                .count(),
            1,
            "exactly one Some row in the whole table (the dead pair still \
             dies)"
        );
        assert!(out.consts.contains(&ConstVal::TypeId(live)));
        assert!(out.funcs.iter().all(|f| f.ret != dead));
        assert!(out.inst_types.iter().all(|r| r.ty == live));
        assert!(out.inst_fns.iter().all(|r| match &r.kind {
            InstFnKind::Free { subst, origins, .. } => {
                subst != &vec![dead] && origins != &vec![dead]
            }
            InstFnKind::Method { subst, origins, .. } => {
                subst != &vec![dead] && origins != &vec![dead]
            }
            InstFnKind::HostThunk { .. } => true,
        }));
        assert!(out
            .exports
            .funcs
            .iter()
            .all(|f| f.params == vec![live] && f.ret == live));
        assert!(out.exports.consts.iter().all(|c| c.ty == live));
        assert!(out
            .exports
            .type_blocks
            .iter()
            .all(|(_, rows)| rows.iter().all(|t| match &t.kind {
                TyKind::Opt { elem } => *elem == live,
                TyKind::Struct { .. } => t.inst.as_ref().is_some_and(|i| {
                    i.base == live && i.args.iter().all(|&a| a == live || a == TY_I32)
                }),
                _ => false,
            })));
        assert!(out.exports.type_exports.iter().all(|t| {
            t.impls == vec![live] && TypeId::pack(t.scope.expect("spelled"), t.local) == live
        }));
        assert!(out
            .exports
            .fn_generics
            .iter()
            .all(|g| g.args == vec![live] && g.ret == live));
        assert!(out.exports.ifaces.iter().all(|t| t
            .methods
            .iter()
            .all(|m| m.params == vec![live] && m.ret == live)));
        assert!(out.exports.inherents.iter().all(|ih| {
            ih.target == live
                && ih
                    .methods
                    .iter()
                    .all(|m| m.params == vec![live] && m.ret != dead)
        }));
    }
}

// ---------------------------------------------------------------------------
// the family-claim law: an anonymous type is one row per program
// ---------------------------------------------------------------------------

/// The five anonymous structural family rows — the ledger pin's list
/// (a tuple, `?T`, `[T]`, `map<K, V>`, `fn(..)`) — interned through the
/// unit's own table in one fixed order, one `ConstVal::TypeId` const
/// per row so every row's pair rides the program.
fn family_rows(p: &mut Program) {
    let tuple = p.types.intern(RutType {
        name: rut_ir::Name::new(sym::TUPLE, "(i32, i32)"),
        inst: None,
        kind: TyKind::Struct {
            fields: vec![
                FieldInfo {
                    name: rut_ir::Name::new(sym::TUPLE, "0"),
                    ty: TY_I32,
                    vis: FieldVis::Pub,
                    is_const: false,
                },
                FieldInfo {
                    name: rut_ir::Name::new(sym::TUPLE, "1"),
                    ty: TY_I32,
                    vis: FieldVis::Pub,
                    is_const: false,
                },
            ],
        },
    });
    p.consts.push(ConstVal::TypeId(tuple));
    let opt = p.types.intern(RutType {
        name: rut_ir::Name::new(sym::OPT, "?i32"),
        inst: None,
        kind: TyKind::Opt { elem: TY_I32 },
    });
    p.consts.push(ConstVal::TypeId(opt));
    let array = p.types.intern(RutType {
        name: rut_ir::Name::new(sym::ARRAY, "Array<i32>"),
        inst: None,
        kind: TyKind::Array { elem: TY_I32 },
    });
    p.consts.push(ConstVal::TypeId(array));
    let map = p.types.intern(RutType {
        name: rut_ir::Name::new(sym::MAP, "map<i32, i32>"),
        inst: None,
        kind: TyKind::Map {
            key: TY_I32,
            val: TY_I32,
        },
    });
    p.consts.push(ConstVal::TypeId(map));
    let fnty = p.types.intern(RutType {
        name: rut_ir::Name::new(sym::FN, "fn(i32) -> nil"),
        inst: None,
        kind: TyKind::Fn {
            params: vec![TY_I32],
            ret: TY_NIL,
        },
    });
    p.consts.push(ConstVal::TypeId(fnty));
}

/// Two units intern the same five family rows: every copy after the
/// first module in link order dies into the claim — every const pair
/// lands on `a`'s row — and nothing moves (the dead copy stays in its
/// own block, unreferenced; the totality walk found no survivor).
#[test]
fn anonymous_families_are_one_row_per_program() {
    let mut names = Interner::new();
    let mut a = module("a", 1, false, &mut names);
    let mut b = module("b", 2, false, &mut names);
    family_rows(&mut a);
    family_rows(&mut b);
    let out = Linker::link(vec![a, b]).expect("link");

    for l in 0..5u32 {
        assert_eq!(
            out.consts[l as usize],
            ConstVal::TypeId(TypeId::pack(1, l)),
            "a's own pair, the first module in link order"
        );
        assert_eq!(
            out.consts[5 + l as usize],
            ConstVal::TypeId(TypeId::pack(1, l)),
            "b's copy lands on the claim"
        );
        // nothing moves: b's dead copy stays in its block
        assert!(
            out.types.try_type_at(TypeId::pack(2, l)).is_some(),
            "b's row {l} still answers"
        );
    }
}

/// A nested family row follows its parts through the mount's remap:
/// `b`'s surviving `?(i64, i64)` reads `a`'s claimed `(i64, i64)` as
/// its element after link.
#[test]
fn a_nested_anonymous_row_follows_its_parts() {
    let mut names = Interner::new();
    let mut a = module("a", 1, false, &mut names);
    let mut b = module("b", 2, false, &mut names);
    let tuple = |p: &mut Program| {
        p.types.intern(RutType {
            name: rut_ir::Name::new(sym::TUPLE, "(i64, i64)"),
            inst: None,
            kind: TyKind::Struct {
                fields: vec![
                    FieldInfo {
                        name: rut_ir::Name::new(sym::TUPLE, "0"),
                        ty: TY_I64,
                        vis: FieldVis::Pub,
                        is_const: false,
                    },
                    FieldInfo {
                        name: rut_ir::Name::new(sym::TUPLE, "1"),
                        ty: TY_I64,
                        vis: FieldVis::Pub,
                        is_const: false,
                    },
                ],
            },
        })
    };
    let a_tuple = tuple(&mut a);
    a.consts.push(ConstVal::TypeId(a_tuple));
    let b_tuple = tuple(&mut b);
    b.consts.push(ConstVal::TypeId(b_tuple));
    let b_opt = b.types.intern(RutType {
        name: rut_ir::Name::new(sym::OPT, "?(i64, i64)"),
        inst: None,
        kind: TyKind::Opt { elem: b_tuple },
    });
    b.consts.push(ConstVal::TypeId(b_opt));

    let out = Linker::link(vec![a, b]).expect("link");
    // b's tuple const lands on a's claimed row (a's const is consts[0])
    assert_eq!(out.consts[1], ConstVal::TypeId(a_tuple), "the tuple claim");
    // b's opt row SURVIVES — a spells no opt — and its const keeps
    // b's own pair
    assert_eq!(out.consts[2], ConstVal::TypeId(b_opt), "the opt survives");
    assert!(
        matches!(out.types.kind(b_opt), TyKind::Opt { elem } if *elem == a_tuple),
        "the surviving row's element reads the claim after link"
    );
}

/// The never-competitors: two units' `Point` (declared), two units'
/// frame-shaped rows (the identity-bearing engine family) and two
/// units' `(#T, i32)` rows (a template's family over a placeholder)
/// all stay distinct after link.
#[test]
fn declared_identity_bearing_and_template_rows_stay_nominal() {
    let mut names = Interner::new();
    let nominal = |p: &mut Program, names: &mut Interner| {
        // a declared row: `Point` in two packages is two types
        let point = p.types.intern_own(RutType {
            name: rut_ir::Name::new(names.intern("Point"), "Point"),
            inst: None,
            kind: TyKind::Struct { fields: vec![] },
        });
        p.consts.push(ConstVal::TypeId(point));
        // an identity-bearing engine row: the frame is a per-site
        // singleton minted through `push`
        let frame = p.types.push(RutType {
            name: rut_ir::Name::new(sym::FRAME, "#frame@main"),
            inst: None,
            kind: TyKind::AsyncFrame {
                fields: vec![],
                host: false,
            },
        });
        p.consts.push(ConstVal::TypeId(frame));
        // a template's row: the placeholder itself, then a family over it
        let param = p.types.intern(RutType {
            name: rut_ir::Name::new(names.intern("T"), "#T"),
            inst: None,
            kind: TyKind::Param {
                name: rut_ir::Name::new(names.intern("T"), "T"),
            },
        });
        p.consts.push(ConstVal::TypeId(param));
        let tpl = p.types.intern(RutType {
            name: rut_ir::Name::new(sym::TUPLE, "(#T, i32)"),
            inst: None,
            kind: TyKind::Struct {
                fields: vec![
                    FieldInfo {
                        name: rut_ir::Name::new(sym::TUPLE, "0"),
                        ty: param,
                        vis: FieldVis::Pub,
                        is_const: false,
                    },
                    FieldInfo {
                        name: rut_ir::Name::new(sym::TUPLE, "1"),
                        ty: TY_I32,
                        vis: FieldVis::Pub,
                        is_const: false,
                    },
                ],
            },
        });
        p.consts.push(ConstVal::TypeId(tpl));
        (point, frame, tpl)
    };
    let (mut a, mut b) = (
        module("a", 1, false, &mut names),
        module("b", 2, false, &mut names),
    );
    let (pa, fa, ta) = nominal(&mut a, &mut names);
    let (pb, fb, tb) = nominal(&mut b, &mut names);
    let out = Linker::link(vec![a, b]).expect("link");

    // a's consts land at [0..4], b's at [4..8]; every pair keeps its
    // own row's pair (nothing claimed, nothing redirected)
    assert_eq!(out.consts[0], ConstVal::TypeId(pa));
    assert_eq!(out.consts[1], ConstVal::TypeId(fa));
    assert_eq!(out.consts[3], ConstVal::TypeId(ta));
    assert_eq!(out.consts[4], ConstVal::TypeId(pb));
    assert_eq!(out.consts[5], ConstVal::TypeId(fb));
    assert_eq!(out.consts[7], ConstVal::TypeId(tb));
    assert_ne!(pa, pb, "two Points stay two types");
    assert_ne!(fa, fb, "two frames stay two singletons");
    assert_ne!(ta, tb, "a template's family never competes");
}
