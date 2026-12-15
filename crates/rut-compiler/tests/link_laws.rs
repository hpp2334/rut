//! The link pass's mechanical laws: the no-rebase mount (a module's
//! ids ARE the linked ids), the duplicate-module refusal, the
//! one-block-per-scope law's loud arm, the global interface merge, and
//! the async weave's first-writer-wins dedup with the yield-slot
//! re-lay.

use rut_compiler::link::link;
use rut_ir::ops::Op;
use rut_ir::program::{ConstVal, FuncCode, IfaceDesc, IfaceMethod, Program};
use rut_ir::types::{FieldInfo, FieldVis, RutType, TyKind, TypeId, TypeTable, TY_I32};

fn module(name: &str, scope: rut_ir::ScopeId, with_point: bool) -> Program {
    let mut p = Program {
        name: name.to_string(),
        scope,
        types: TypeTable::new_module(scope),
        ..Program::default()
    };
    if with_point {
        let point = p.interner.intern("Point");
        let x = p.interner.intern("x");
        let pid = p.types.intern_own(RutType {
            name: point,
            kind: TyKind::Struct {
                fields: vec![FieldInfo {
                    name: x,
                    ty: TY_I32,
                    vis: FieldVis::Pub,
                    is_const: false,
                }],
            },
        });
        p.consts.push(ConstVal::TypeId(pid));
    }
    let main = p.interner.intern("main");
    p.funcs.push(FuncCode {
        name: main,
        params: vec![],
        ret: TY_I32,
        n_captures: 0,
        regs: vec![TY_I32],
        argv: vec![],
        labels: vec![],
        code: vec![Op::Const { dst: 0, k: 0 }, Op::Ret { val: Some(0) }],
        spans: vec![],
        pos: vec![],
        host_id: None,
    });
    p.offers.push((main, 0));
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

#[test]
fn links_and_mounts_types_and_funcs() {
    let a = module("a", 1, true);
    let b = module("b", 2, true);
    let out = link(vec![a, b]).expect("link");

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
    let main = out.interner.lookup("main").unwrap();
    assert_eq!(out.offers, vec![(main, 0), (main, 1)]);
    assert_eq!(out.funcs[1].code[0], Op::Const { dst: 0, k: 1 });
    // boot block is not duplicated
    assert_eq!(out.type_name(TY_I32), "i32");
    // the name rebase merged both interners: both Points resolve,
    // and each module's "x" field name is one shared symbol
    let fields = match &out.types.type_at(pa).kind {
        TyKind::Struct { fields } => fields.clone(),
        _ => panic!("expected a record"),
    };
    assert_eq!(out.name_of(fields[0].name), "x");
}

#[test]
fn duplicate_module_is_an_error() {
    let err = link(vec![module("a", 1, false), module("a", 1, false)]).unwrap_err();
    assert!(err.to_string().contains("duplicate module `a`"), "{err}");
}

/// A scope re-emitted with different rows is a link error — the
/// one-block-per-scope law's loud arm (here: two units claiming one
/// scope with different own rows; an agreeing re-emission mounts
/// once, silently).
#[test]
fn a_scope_re_emitted_with_different_rows_is_an_error() {
    let a = module("a", 3, true);
    let mut b = module("b", 3, false);
    // b claims the same scope with a different own row
    let other = b.interner.intern("Other");
    b.types.intern_own(RutType {
        name: other,
        kind: TyKind::Nil,
    });
    let err = link(vec![a, b]).unwrap_err();
    assert!(
        err.to_string()
            .contains("scope 3 re-emitted with different rows"),
        "{err}"
    );
}

/// A module carrying one trait `Shape` (1 method) and naming it from
/// an op. `slot` is a module-local id; both copies declare the
/// "same" trait, so link must dedup them into ONE global trait.
fn trait_module(name: &str) -> Program {
    let mut p = Program {
        name: name.to_string(),
        types: TypeTable::boot(),
        ..Program::default()
    };
    let shape = p.interner.intern("Shape");
    let area = p.interner.intern("area");
    p.ifaces.push(IfaceDesc {
        name: shape,
        methods: vec![IfaceMethod {
            name: area,
            params: vec![],
            ret: TY_I32,
            is_async: false,
        }],
    });
    p.iface_slots.push((0, 0));
    let main = p.interner.intern("main");
    p.funcs.push(FuncCode {
        name: main,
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
        host_id: None,
    });
    p.offers.push((main, 0));
    p
}

#[test]
fn same_iface_across_modules_merges_into_one_global_iface() {
    // a: declares the interface; b: binds it as an extern (its own
    // copy of the descriptor) and calls through a slot
    let a = trait_module("a");
    let b = trait_module("b");
    let out = link(vec![a, b]).expect("link");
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
    let mut a = module("a", 1, false);
    let mut b = module("b", 2, false);
    // one iface per unit (distinct names): b's local slot 0 is its
    // own iface, which lands on GLOBAL slot 1
    for (p, name) in [(&mut a, "A1"), (&mut b, "B1")] {
        let i = p.interner.intern(name);
        p.ifaces.push(IfaceDesc {
            name: i,
            methods: vec![IfaceMethod {
                name: p.interner.intern("m"),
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
    // the dedup entry: two rows for one frame type, first wins
    b.frame_yield_slots.push((TypeId::pack(1, 3), 2));
    b.frame_yield_slots.push((TypeId::pack(1, 3), 7));
    // the re-lay entry: b's local slot 0 aims at its own iface —
    // global slot 1 after the enumeration
    b.frame_yield_slots.push((TypeId::pack(2, 9), 0));
    let out = link(vec![a, b]).expect("link");
    assert_eq!(
        out.async_rows.len(),
        1,
        "one row for the shared (kind, key)"
    );
    assert_eq!(out.async_rows[0], row, "the first writer's row");
    assert_eq!(
        out.frame_yield_slots,
        vec![(TypeId::pack(1, 3), 2), (TypeId::pack(2, 9), 1)],
        "the slots dedup by frame type (first writer wins) and re-lay \
         through the global iface enumeration"
    );
}
