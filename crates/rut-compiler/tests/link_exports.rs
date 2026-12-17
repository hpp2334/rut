//! The linked record carries its merged exports — the exports law's
//! link half. Link collects every unit's rebased rows into
//! `Program::exports`: the union, row for row, in link order. The pin
//! asserts the merged rows equal the units' rebased rows exactly
//! (funcs, consts, type_exports, type_blocks).

use rut_compiler::Linker;
use rut_ir::id::TypeId;
use rut_ir::ops::Op;
use rut_ir::program::{ExportedConst, ExportedFn, ExportedType, FuncCode, Program};
use rut_ir::types::{FieldInfo, FieldVis, RutType, TyKind, TypeTable, TY_F64, TY_I32};
use rut_ir::Interner;

/// A one-type unit: `main` plus one exported fn over the type, with a
/// hand-built export record. The rows spell the unit's packed
/// `(scope, local)` vocabulary — the law every compiled unit's exports
/// speak (the type's own row packs under the unit's scope; fn locals
/// are the unit's own fn ids). Every name interns into `names` — the
/// ONE session table the units share (R3); the link stamps it.
fn unit(
    name: &str,
    scope: u16,
    ty_name: &str,
    export: &str,
    const_name: &str,
    const_bits: u64,
    names: &mut Interner,
) -> Program {
    let mut p = Program {
        name: name.to_string(),
        scope,
        types: TypeTable::new_module(scope),
        ..Program::default()
    };
    let mut label = |s: &str| rut_ir::Name::new(names.intern(s), s);
    let tname = label(ty_name);
    let ty_id = p.types.intern_own(RutType {
        name: tname.clone(),
        inst: None,
        kind: TyKind::Struct {
            fields: vec![FieldInfo {
                name: label("v"),
                ty: TY_I32,
                vis: FieldVis::Pub,
                is_const: false,
            }],
        },
    });
    let _main = label("main");
    let fname = label(export);
    for text in ["main", export] {
        p.funcs.push(FuncCode {
            name: text.into(),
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
    }
    p.offers.push(("main".into(), 0));
    // the exported fn answers in the unit's own type (its packed row)
    p.exports.funcs.push(ExportedFn {
        name: fname,
        module: Box::default(),
        params: vec![],
        ret: ty_id,
        local: 1,
        scope: None,
        is_async: false,
        host: None,
        type_params: 0,
        gated_origin: false,
        linkage: rut_ir::program::Linkage::Plain,
    });
    p.exports.consts.push(ExportedConst {
        name: label(const_name),
        module: Box::default(),
        ty: TY_F64,
        bits: const_bits,
    });
    // the carried block: the unit's own rows verbatim, keyed by its scope
    let own = p.types.blocks[scope as usize].as_ref().expect("own block");
    p.exports.type_blocks.push((scope, own.rows.clone()));
    p.exports.type_exports.push(ExportedType {
        name: tname,
        module: Box::default(),
        local: ty_id.local_id(),
        is_generic: false,
        params: Vec::new(),
        scope: None,
        owner: None,
        impls: Vec::new(),
        gated_origin: false,
        linkage: rut_ir::program::Linkage::Plain,
    });
    p
}

#[test]
fn the_merged_exports_are_the_union_of_the_units_rebased_rows() {
    // geo: main(0) + origin(1), exporting origin, Point, PI.
    // app: main(0) + mk(1), exporting mk, Todo, E — plus one `pub use`
    // re-export row aliasing geo's origin (the v27 pair spelling).
    let mut names = Interner::new();
    let geo = unit(
        "geo",
        7,
        "Point",
        "origin",
        "PI",
        3.5f64.to_bits(),
        &mut names,
    );
    let mut app = unit("app", 9, "Todo", "mk", "E", 1.25f64.to_bits(), &mut names);
    app.exports.funcs.push(ExportedFn {
        name: rut_ir::Name::new(names.intern("reorigin"), "reorigin"),
        module: Box::default(),
        params: vec![],
        ret: TY_I32,
        local: 1,               // geo's origin, in geo's fn table
        scope: Some(geo.scope), // the DECLARING unit's scope (v27)
        is_async: false,
        host: None,
        type_params: 0,
        gated_origin: false,
        linkage: rut_ir::program::Linkage::Plain,
    });

    let out = Linker::link(vec![geo, app]).expect("link");

    // ---- funcs: names pass through, signatures verbatim packed, fn
    // locals rebased into the merged table, scope pairs consumed
    assert_eq!(out.funcs.len(), 4, "geo main+origin, app main+mk");
    let geo_point = TypeId::pack(7, 0); // geo's Point, in the merged blocks
    assert_eq!(out.exports.funcs.len(), 3, "one row per unit export");
    assert_eq!(out.exports.funcs[0].name.text.as_ref(), "origin");
    assert_eq!(
        out.exports.funcs[0].ret, geo_point,
        "signatures ride packed"
    );
    assert_eq!(out.exports.funcs[0].local, 1, "geo's origin -> global 1");
    assert_eq!(out.exports.funcs[0].scope, None, "the pair is consumed");
    assert_eq!(out.exports.funcs[1].name.text.as_ref(), "mk");
    assert_eq!(
        out.exports.funcs[1].local, 3,
        "app's mk lands after geo's two fns"
    );
    assert_eq!(out.exports.funcs[1].scope, None);
    assert_eq!(
        out.exports.funcs[2].name.text.as_ref(),
        "reorigin",
        "the re-export row rides"
    );
    assert_eq!(
        out.exports.funcs[2].local, 1,
        "the declaring pair (geo, 1) resolved onto origin's global id"
    );
    assert_eq!(out.exports.funcs[2].scope, None);

    // ---- consts: the union, names verbatim, payloads verbatim
    assert_eq!(out.exports.consts.len(), 2);
    assert_eq!(out.exports.consts[0].name.text.as_ref(), "PI");
    assert_eq!(out.exports.consts[0].ty, TY_F64);
    assert_eq!(out.exports.consts[0].bits, 3.5f64.to_bits());
    assert_eq!(out.exports.consts[1].name.text.as_ref(), "E");
    assert_eq!(out.exports.consts[1].bits, 1.25f64.to_bits());

    // ---- type_exports: the ordinary rows' exporter scope spelled out
    // (a union of units leaves `None`'s "the exporter's own scope"
    // ambiguous), block-relative locals verbatim
    assert_eq!(out.exports.type_exports.len(), 2);
    assert_eq!(out.exports.type_exports[0].name.text.as_ref(), "Point");
    assert_eq!(out.exports.type_exports[0].scope, Some(7));
    assert_eq!(out.exports.type_exports[0].local, 0);
    assert_eq!(out.exports.type_exports[1].name.text.as_ref(), "Todo");
    assert_eq!(out.exports.type_exports[1].scope, Some(9));
    assert_eq!(out.exports.type_exports[1].local, 0);

    // ---- the carried blocks: the units' blocks verbatim, keyed by
    // their own scopes — every unit's packed ids stay resolvable
    assert_eq!(out.exports.type_blocks.len(), 2, "one block per unit");
    assert_eq!(out.exports.type_blocks[0].0, 7);
    assert_eq!(out.exports.type_blocks[0].1[0].name.text.as_ref(), "Point");
    assert_eq!(out.exports.type_blocks[1].0, 9);
    assert_eq!(out.exports.type_blocks[1].1[0].name.text.as_ref(), "Todo");

    // ---- the populated record rides the program: the linked record
    // carries the merged vocabulary itself
    assert!(!out.exports.type_exports.is_empty(), "the type row rides");
    assert!(!out.funcs.is_empty(), "the fn bodies ride");
}

#[test]
fn one_unit_links_to_its_own_rebased_exports() {
    // flatten = link of one: the record's rows are the unit's rows with
    // the fn locals rebased (identity here) and the export scope
    // spelled out — never an empty record
    let mut names = Interner::new();
    let p = unit(
        "solo",
        4,
        "Point",
        "origin",
        "PI",
        3.5f64.to_bits(),
        &mut names,
    );
    let out = Linker::link(vec![p]).expect("link");
    assert_eq!(out.exports.funcs.len(), 1);
    assert_eq!(out.exports.funcs[0].scope, None);
    assert_eq!(out.exports.funcs[0].local, 1);
    assert_eq!(out.exports.type_exports[0].scope, Some(4));
    assert_eq!(
        out.exports.type_blocks,
        vec![(4, vec![out_row(&out, TypeId::pack(4, 0))])]
    );
}

/// The row at `id` in a linked program's table (the test helper: the
/// pair reads straight through the mounted blocks).
fn out_row(p: &Program, id: TypeId) -> RutType {
    p.types.type_at(id).clone()
}

#[test]
fn declared_conformance_pairs_merge_and_relay_through_the_global_iface() {
    use rut_ir::program::{IfaceDesc, IfaceMethod};
    use rut_ir::types::TY_NIL;

    fn with_impl(mut p: Program, scope: u16, names: &mut Interner) -> Program {
        let shape = names.intern("Shape");
        let mut label = |s: &str| rut_ir::Name::new(names.intern(s), s);
        let obj = label("[interface] Shape");
        let obj_id = p.types.intern_own(RutType {
            name: obj,
            inst: None,
            kind: TyKind::IfaceObj {
                iface_id: 0,
                base: shape,
                args: vec![],
            },
        });
        let data_id = TypeId::pack(scope, 0);
        p.ifaces.push(IfaceDesc {
            name: label("Shape"),
            base: shape,
            args: vec![],
            generics: 0,
            methods: vec![IfaceMethod {
                name: label("area"),
                params: vec![],
                ret: TY_NIL,
                is_async: false,
            }],
        });
        p.iface_slots.push((0, 0));
        let own = p.types.blocks[scope as usize].as_ref().expect("own block");
        // the carried block refreshes: the [interface] row joined the
        // unit's rows after `unit` snapshotted them
        p.exports.type_blocks.retain(|(s, _)| *s != scope);
        p.exports.type_blocks.push((scope, own.rows.clone()));
        p.exports.type_exports[0].impls.push(obj_id);
        p.type_impls.push((data_id, 0));
        // the declared pair's fill: link refuses a declared pair whose
        // row is unfilled (the declared-fill law's completeness check),
        // so the fixture lays the slot exactly as a compiled unit would
        // — iface 0's member 0 binds fid 0, on the declared type's row
        p.vtables = p
            .types
            .blocks
            .iter()
            .map(|b| vec![Vec::new(); b.as_ref().map_or(0, |b| b.rows.len())])
            .collect();
        p.vtables[scope as usize][0] = vec![Some(0)];
        p.disposal_impls = p
            .types
            .blocks
            .iter()
            .map(|b| vec![None; b.as_ref().map_or(0, |b| b.rows.len())])
            .collect();
        p
    }

    let mut names = Interner::new();
    let a = with_impl(
        unit("a", 7, "Point", "origin", "PI", 1, &mut names),
        7,
        &mut names,
    );
    let b = with_impl(
        unit("b", 9, "Todo", "mk", "E", 2, &mut names),
        9,
        &mut names,
    );
    let out = Linker::link(vec![a, b]).expect("link");
    assert_eq!(out.ifaces.len(), 1, "one global Shape");
    assert_eq!(out.type_impls.len(), 2, "both declarations ride");
    assert!(out.type_impls.iter().all(|&(_, i)| i == 0));
    let types: Vec<u32> = out.type_impls.iter().map(|&(t, _)| t.as_bits()).collect();
    // each declaration lands on its OWN row — the pairs never moved
    assert!(types.contains(&TypeId::pack(7, 0).as_bits()));
    assert!(types.contains(&TypeId::pack(9, 0).as_bits()));
    // the export rows keep the packed impl ids, resolvable through the
    // carried blocks
    for t in &out.exports.type_exports {
        assert_eq!(t.impls.len(), 1);
    }
}
