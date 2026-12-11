//! The linked record carries its merged surface — the surfacing law's
//! link half. Link collects every unit's rebased rows into
//! `Program::surface`: the union, row for row, in link order. The pin
//! asserts the merged rows equal the units' rebased rows exactly
//! (funcs, consts, type_exports, scope_blocks), and that the populated
//! record rides the wire — encode → decode round-trips it, the surface
//! validation accepting the merged vocabulary.

use rut_core::binary::{decode, encode, FuncCode, Program, SurfaceConst, SurfaceFn, SurfaceType};
use rut_core::link::link;
use rut_core::ops::Op;
use rut_core::types::{FieldInfo, FieldVis, RutType, TyKind, TypeTable, TY_F64, TY_I32};
use rut_core::PackedId;

/// A dense one-type unit: `main` plus one exported fn over the type,
/// with a hand-built surface. The rows spell the unit's packed
/// `(scope, local)` vocabulary — the law every compiled unit's surface
/// speaks (the type's own row packs under the unit's scope; fn locals
/// are the unit's dense ids).
fn unit(
    name: &str,
    scope: u16,
    ty_name: &str,
    export: &str,
    const_name: &str,
    const_bits: u64,
) -> Program {
    let mut p = Program {
        name: name.to_string(),
        scope,
        types: TypeTable::boot(),
        ..Program::default()
    };
    let tname = p.interner.intern(ty_name);
    p.types.types.push(RutType {
        name: tname,
        kind: TyKind::Data {
            fields: vec![FieldInfo {
                name: p.interner.intern("v"),
                ty: TY_I32,
                vis: FieldVis::Pub,
                is_const: false,
            }],
        },
    });
    let packed_ty = PackedId::pack(scope, 0).bits();
    let main = p.interner.intern("main");
    let fname = p.interner.intern(export);
    for name in [main, fname] {
        p.funcs.push(FuncCode {
            name,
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
    }
    p.exports.push((main, 0));
    // the exported fn answers in the unit's own type (its packed row)
    p.surface.funcs.push(SurfaceFn {
        name: fname,
        params: vec![],
        ret: packed_ty,
        local: 1,
        scope: None,
        is_async: false,
        host: None,
        type_params: 0,
        gated_origin: false,
        linkage: rut_core::binary::SurfaceLinkage::Plain,
    });
    p.surface.consts.push(SurfaceConst {
        name: p.interner.intern(const_name),
        ty: TY_F64,
        bits: const_bits,
    });
    p.surface.types = p.types.types[TypeTable::boot().types.len()..].to_vec();
    p.surface.scope_blocks.push((scope, 0));
    p.surface.type_exports.push(SurfaceType {
        name: tname,
        local: 0,
        is_generic: false,
        params: Vec::new(),
        scope: None,
        owner: None,
        impls: Vec::new(),
        gated_origin: false,
        linkage: rut_core::binary::SurfaceLinkage::Plain,
    });
    p
}

#[test]
fn the_merged_surface_is_the_union_of_the_units_rebased_rows() {
    // geo: main(0) + origin(1), exporting origin, Point, PI.
    // app: main(0) + mk(1), exporting mk, Todo, E — plus one `pub use`
    // re-export row aliasing geo's origin (the v27 pair spelling).
    let geo = unit("geo", 7, "Point", "origin", "PI", 3.5f64.to_bits());
    let mut app = unit("app", 9, "Todo", "mk", "E", 1.25f64.to_bits());
    app.surface.funcs.push(SurfaceFn {
        name: app.interner.intern("reorigin"),
        params: vec![],
        ret: TY_I32,
        local: 1,               // geo's origin, in geo's fn table
        scope: Some(geo.scope), // the DECLARING unit's scope (v27)
        is_async: false,
        host: None,
        type_params: 0,
        gated_origin: false,
        linkage: rut_core::binary::SurfaceLinkage::Plain,
    });

    let out = link(vec![geo, app]).expect("link");

    // the producer law: the merged surface's names ARE the program's
    assert_eq!(out.surface.names, out.interner);

    // ---- funcs: names re-interned, signatures verbatim packed, fn
    // locals rebased into the merged table, scope pairs consumed
    assert_eq!(out.funcs.len(), 4, "geo main+origin, app main+mk");
    let origin = out.interner.lookup("origin").expect("origin survived");
    let mk = out.interner.lookup("mk").expect("mk survived");
    let reorigin = out.interner.lookup("reorigin").expect("reorigin survived");
    let geo_point = PackedId::pack(7, 0).bits(); // geo's Point, in the merged blocks
    assert_eq!(out.surface.funcs.len(), 3, "one row per unit export");
    assert_eq!(out.surface.funcs[0].name, origin);
    assert_eq!(
        out.surface.funcs[0].ret, geo_point,
        "signatures ride packed"
    );
    assert_eq!(out.surface.funcs[0].local, 1, "geo's origin -> global 1");
    assert_eq!(out.surface.funcs[0].scope, None, "the pair is consumed");
    assert_eq!(out.surface.funcs[1].name, mk);
    assert_eq!(
        out.surface.funcs[1].local, 3,
        "app's mk lands after geo's two fns"
    );
    assert_eq!(out.surface.funcs[1].scope, None);
    assert_eq!(
        out.surface.funcs[2].name, reorigin,
        "the re-export row rides"
    );
    assert_eq!(
        out.surface.funcs[2].local, 1,
        "the declaring pair (geo, 1) resolved onto origin's global id"
    );
    assert_eq!(out.surface.funcs[2].scope, None);

    // ---- consts: the union, names re-interned, payloads verbatim
    assert_eq!(out.surface.consts.len(), 2);
    let pi = out.interner.lookup("PI").expect("PI survived");
    let e = out.interner.lookup("E").expect("E survived");
    assert_eq!(out.surface.consts[0].name, pi);
    assert_eq!(out.surface.consts[0].ty, TY_F64);
    assert_eq!(out.surface.consts[0].bits, 3.5f64.to_bits());
    assert_eq!(out.surface.consts[1].name, e);
    assert_eq!(out.surface.consts[1].bits, 1.25f64.to_bits());

    // ---- type_exports: the ordinary rows' exporter scope spelled out
    // (a union of units leaves `None`'s "the exporter's own scope"
    // ambiguous), block-relative locals verbatim
    assert_eq!(out.surface.type_exports.len(), 2);
    let point = out.interner.lookup("Point").expect("Point survived");
    let todo = out.interner.lookup("Todo").expect("Todo survived");
    assert_eq!(out.surface.type_exports[0].name, point);
    assert_eq!(out.surface.type_exports[0].scope, Some(7));
    assert_eq!(out.surface.type_exports[0].local, 0);
    assert_eq!(out.surface.type_exports[1].name, todo);
    assert_eq!(out.surface.type_exports[1].scope, Some(9));
    assert_eq!(out.surface.type_exports[1].local, 0);

    // ---- the carried blocks: app's offsets shifted behind geo's
    // descriptor segment, so every unit's packed ids stay resolvable
    assert_eq!(out.surface.types.len(), 2, "one descriptor per unit");
    assert_eq!(out.name_of(out.surface.types[0].name), "Point");
    assert_eq!(out.name_of(out.surface.types[1].name), "Todo");
    assert_eq!(out.surface.scope_blocks, vec![(7, 0), (9, 1)]);

    // ---- the populated record rides the wire: validation accepts the
    // merged vocabulary, and decode lands every row back exactly
    let bytes = encode(&out);
    let back = decode(&bytes).expect("the merged record decodes");
    assert_eq!(back.surface, out.surface, "row for row across the wire");
    assert_eq!(back.funcs.len(), out.funcs.len());
}

#[test]
fn one_unit_links_to_its_own_rebased_surface() {
    // flatten = link of one: the record's rows are the unit's rows with
    // the fn locals rebased (identity here) and the export scope
    // spelled out — never an empty surface
    let p = unit("solo", 4, "Point", "origin", "PI", 3.5f64.to_bits());
    let out = link(vec![p]).expect("link");
    assert_eq!(out.surface.funcs.len(), 1);
    assert_eq!(out.surface.funcs[0].scope, None);
    assert_eq!(out.surface.funcs[0].local, 1);
    assert_eq!(out.surface.type_exports[0].scope, Some(4));
    assert_eq!(out.surface.scope_blocks, vec![(4, 0)]);
    let back = decode(&encode(&out)).expect("decode");
    assert_eq!(back.surface, out.surface);
}

#[test]
fn declared_conformance_pairs_merge_and_relay_through_the_global_iface() {
    use rut_core::binary::{IfaceDesc, IfaceMethod};
    use rut_core::types::TY_NIL;

    fn with_impl(mut p: Program, scope: u16) -> Program {
        let shape = p.interner.intern("Shape");
        let obj = p.interner.intern("[interface] Shape");
        p.types.types.push(RutType {
            name: obj,
            kind: TyKind::IfaceObj { iface_id: 0 },
        });
        p.ifaces.push(IfaceDesc {
            name: shape,
            methods: vec![IfaceMethod {
                name: p.interner.intern("area"),
                params: vec![],
                ret: TY_NIL,
                is_async: false,
            }],
        });
        p.surface.types = p.types.types[TypeTable::boot().types.len()..].to_vec();
        p.surface.type_exports[0]
            .impls
            .push(PackedId::pack(scope, 1).bits());
        p.type_impls.push((TypeTable::boot().types.len() as u32, 0));
        // the declared pair's fill: link refuses a declared pair whose
        // row is unfilled (the declared-fill law's completeness check),
        // so the fixture lays the slot exactly as a compiled unit would
        // — iface 0's member 0 binds fid 0, on the declared type's dense row
        let boot = TypeTable::boot().types.len() as u32;
        p.iface_slots.push((0, 0));
        p.vtables.resize(boot as usize + 1, Vec::new());
        p.vtables[boot as usize] = vec![Some(0)];
        p
    }

    let a = with_impl(unit("a", 7, "Point", "origin", "PI", 1), 7);
    let b = with_impl(unit("b", 9, "Todo", "mk", "E", 2), 9);
    let out = link(vec![a, b]).expect("link");
    assert_eq!(out.ifaces.len(), 1, "one global Shape");
    assert_eq!(out.type_impls.len(), 2, "both declarations ride");
    assert!(out.type_impls.iter().all(|&(_, i)| i == 0));
    let types: Vec<u32> = out.type_impls.iter().map(|&(t, _)| t).collect();
    let boot = TypeTable::boot().types.len() as u32;
    // each unit carries two rows (the data row + its [interface] row),
    // so the second data row lands two positions after the first
    assert!(types.contains(&boot));
    assert!(types.contains(&(boot + 2)));
    // the surface rows keep the packed impl ids, now resolvable through
    // the shifted merged blocks
    for t in &out.surface.type_exports {
        assert_eq!(t.impls.len(), 1);
    }
}
