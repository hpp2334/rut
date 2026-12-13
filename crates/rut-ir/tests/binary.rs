use rut_ir::binary::{decode, encode};
use rut_ir::program::{
    ExportedConst, ExportedFn, ExportedIface, ExportedType, FuncCode, IfaceDesc, IfaceMethod,
    Linkage, Program,
};
use rut_ir::sym::{self, IdentId};
use rut_ir::types::{
    FieldInfo, FieldVis, RutType, TyKind, TypeId, TypeTable, TY_ERR, TY_F64, TY_I32, TY_NIL,
    TY_STR, TY_U64,
};

fn sample() -> Program {
    let mut p = Program {
        name: "app:demo".into(),
        scope: 7,
        types: TypeTable::new_module(7),
        ..Program::default()
    };
    let point = p.interner.intern("Point");
    let x = p.interner.intern("x");
    let vid = p.interner.intern("Vec");
    let main = p.interner.intern("main");
    p.types.intern_own(RutType {
        name: point,
        kind: TyKind::Struct {
            fields: vec![
                FieldInfo {
                    name: x,
                    ty: TY_I32,
                    vis: FieldVis::Pub,
                    is_const: false,
                },
                FieldInfo {
                    name: vid,
                    ty: TY_STR,
                    vis: FieldVis::Pub,
                    is_const: false,
                },
            ],
        },
    });
    p.ifaces.push(IfaceDesc {
        name: vid,
        methods: vec![IfaceMethod {
            name: sym::LEN,
            params: vec![],
            ret: TY_NIL,
            is_async: false,
        }],
    });
    p.funcs.push(FuncCode {
        name: main,
        params: vec![],
        ret: TY_I32,
        n_captures: 0,
        regs: vec![TY_I32],
        argv: vec![],
        labels: vec![],
        code: vec![],
        spans: vec![],
        pos: vec![],
        host_id: None,
    });
    p.entry_points.push((main, 0));
    p
}

/// The own block's rows — the carried-type fixture every exports test
/// mounts (the exporter's non-boot block, verbatim).
fn own_rows(p: &Program) -> Vec<RutType> {
    p.types.blocks[7]
        .as_ref()
        .expect("the own block is mounted")
        .rows
        .clone()
}

/// The vtable/disposal shapes matching the program's blocks: a slot row
/// per carried type, Nones everywhere.
type Vtables = Vec<Vec<Vec<Option<u32>>>>;
type Disposal = Vec<Vec<Option<u32>>>;

fn nested_shapes(p: &Program) -> (Vtables, Disposal) {
    let vtables = p
        .types
        .blocks
        .iter()
        .map(|b| vec![vec![None; p.iface_slots.len()]; b.as_ref().map_or(0, |b| b.rows.len())])
        .collect();
    let disposal = p
        .types
        .blocks
        .iter()
        .map(|b| vec![None; b.as_ref().map_or(0, |b| b.rows.len())])
        .collect();
    (vtables, disposal)
}

#[test]
fn encode_decode_round_trips_names_and_ids() {
    let p = sample();
    let bytes = encode(&p);
    let q = decode(&bytes).expect("decode");
    assert_eq!(q.funcs.len(), 1);
    assert_eq!(q.name_of(q.funcs[0].name), "main");
    assert_eq!(q.name_of(q.entry_points[0].0), "main");
    assert_eq!(q.type_name(TY_STR), "str");
    let point_row = TypeId::pack(7, 0);
    let data = q.types.type_at(point_row);
    assert_eq!(q.name_of(data.name), "Point");
    if let TyKind::Struct { fields } = &data.kind {
        assert_eq!(q.name_of(fields[0].name), "x");
        assert_eq!(q.name_of(fields[1].name), "Vec");
    } else {
        panic!("expected a record");
    }
    assert_eq!(q.ifaces[0].methods[0].name, sym::LEN);
}

#[test]
fn encoding_is_deterministic() {
    // same AST + same dependency versions → byte-identical
    // binary. Two independent compiles of the same shape must agree.
    let a = encode(&sample());
    let b = encode(&sample());
    assert_eq!(a, b);
}

#[test]
fn map_kind_round_trips_key_and_val() {
    // the map kind (tag 20) carries both leaves through the wire
    let mut p = sample();
    let name = p.interner.intern("map<str, i32>");
    let row = p.types.intern_own(RutType {
        name,
        kind: TyKind::Map {
            key: TY_STR,
            val: TY_I32,
        },
    });
    let q = decode(&encode(&p)).expect("decode");
    assert_eq!(
        q.types.type_at(row).kind,
        TyKind::Map {
            key: TY_STR,
            val: TY_I32,
        }
    );
    assert_eq!(q.type_name(row), "map<str, i32>");
}

#[test]
fn err_kind_tag_round_trips() {
    // the poison type's boot row rides the wire (the whole type
    // table encodes): kind tag 19 out, `TyKind::Err` back in. A
    // CLEAN compile never mints an `Err` row — this exercises the
    // tag arms directly through the boot prefix.
    let p = sample();
    let q = decode(&encode(&p)).expect("decode");
    assert_eq!(q.types.kind(TY_ERR), &TyKind::Err);
    assert_eq!(q.type_name(TY_ERR), "<err>");
}

#[test]
fn async_frame_kind_round_trips_and_struct_stays_tag_8() {
    // the kind law's wire pin: an `AsyncFrame { host: true }` row
    // round-trips through tag 21 — host byte and field rows (the
    // same bytes tag 8 spells) all come back — while a `Struct`
    // row still decodes as the unchanged tag 8.
    let mut p = sample();
    let s0 = p.interner.intern("s0");
    let answer = p.interner.intern("answer");
    let frame_row = p.types.intern_own(RutType {
        name: p.interner.intern("#hframe@probe"),
        kind: TyKind::AsyncFrame {
            host: true,
            fields: vec![
                FieldInfo {
                    name: s0,
                    ty: TY_NIL,
                    vis: FieldVis::Pub,
                    is_const: false,
                },
                FieldInfo {
                    name: answer,
                    ty: TY_F64,
                    vis: FieldVis::Pub,
                    is_const: false,
                },
            ],
        },
    });
    let struct_row = p.types.intern_own(RutType {
        name: p.interner.intern("#hframe@decoy"),
        kind: TyKind::Struct { fields: vec![] },
    });
    let q = decode(&encode(&p)).expect("decode");
    assert_eq!(
        q.types.type_at(frame_row).kind,
        TyKind::AsyncFrame {
            host: true,
            fields: vec![
                FieldInfo {
                    name: s0,
                    ty: TY_NIL,
                    vis: FieldVis::Pub,
                    is_const: false,
                },
                FieldInfo {
                    name: answer,
                    ty: TY_F64,
                    vis: FieldVis::Pub,
                    is_const: false,
                },
            ],
        },
        "tag 21 round-trips the host byte and the field rows"
    );
    assert_eq!(
        q.types.type_at(struct_row).kind,
        TyKind::Struct { fields: vec![] },
        "a Struct row still decodes as tag 8"
    );
}

#[test]
fn block_table_round_trips_through_the_wire() {
    // the v41 id law's falsifier: a program whose table carries
    // several scope blocks (the boot block included, a None gap
    // between them) decodes back block-for-block — ids, vtable rows,
    // and disposal rows all keyed by the packed pairs — and the
    // decoded program re-encodes byte-identically.
    let mut p = sample();
    let mid = p.interner.intern("mid_a");
    p.types.use_block(vec![(
        9,
        vec![RutType {
            name: mid,
            kind: TyKind::Opt { elem: TY_U64 },
        }],
    )]);
    p.iface_slots.push((0, 0));
    let (mut vtables, mut disposal) = nested_shapes(&p);
    vtables[7][0][0] = Some(3);
    disposal[7][0] = Some(4);
    vtables[9][0][0] = Some(5);
    p.vtables = vtables;
    p.disposal_impls = disposal;
    let bytes = encode(&p);
    let q = decode(&bytes).expect("decode");
    assert_eq!(
        q.types.blocks, p.types.blocks,
        "blocks decode back verbatim (gaps too)"
    );
    assert_eq!(q.vtables, p.vtables, "vtables nest back by scope");
    assert_eq!(q.disposal_impls, p.disposal_impls);
    assert_eq!(encode(&q), bytes, "decode → encode is byte-identical");
}

#[test]
fn exports_round_trip_row_for_row() {
    // v16: `Program.exports` is on the wire — decode(encode(p)).exports
    // == p.exports, every row, both ABI lists, ambient bits included
    let mut p = sample();
    let double = p.interner.intern("double");
    let sleep = p.interner.intern("sleep");
    let pi = p.interner.intern("PI");
    let area = p.interner.intern("area");
    let point = p.interner.lookup("Point").unwrap();
    let shape = p.interner.lookup("Vec").unwrap();
    p.exports.funcs.push(ExportedFn {
        name: double,
        params: vec![TY_I32],
        ret: TY_I32,
        local: 0,
        scope: None,
        is_async: false,
        host: None,
        type_params: 0,
        gated_origin: false,
        linkage: Linkage::Plain,
    });
    // a host row: the async lane + the registration name (decl and
    // native modules only)
    p.exports.funcs.push(ExportedFn {
        name: sleep,
        params: vec![],
        ret: TY_NIL,
        local: 0,
        scope: None,
        is_async: true,
        host: Some(p.interner.intern("rt::sleep")),
        type_params: 0,
        gated_origin: false,
        linkage: Linkage::Host,
    });
    p.exports.consts.push(ExportedConst {
        name: pi,
        ty: TY_F64,
        bits: 3.5f64.to_bits(),
    });
    // the carried non-boot block: exactly the Point row, under the
    // exporter's scope
    p.exports.type_blocks = vec![(7, own_rows(&p))];
    p.exports.type_exports.push(ExportedType {
        name: point,
        local: 0,
        is_generic: false,
        params: Vec::new(),
        scope: None,
        owner: None,
        impls: Vec::new(),
        gated_origin: false,
        linkage: Linkage::Plain,
    });
    p.exports.ifaces.push(ExportedIface {
        local: 0,
        name: shape,
        generics: 0,
        methods: vec![IfaceMethod {
            name: area,
            params: vec![TY_I32],
            ret: TY_NIL,
            is_async: false,
        }],
    });
    // the producer's law (the compiler mounts a clone of the
    // program interner — `ModuleExports::names`): the exports' names
    // ARE the program's
    p.exports.names = p.interner.clone();

    let bytes = encode(&p);
    let q = decode(&bytes).expect("decode");
    assert_eq!(q.exports, p.exports);
    // the decoded exports share the program's rebuilt interner —
    // its names are ids into the one table, like the compiler's
    assert_eq!(q.exports.names, q.interner);
}

#[test]
fn wire_roundtrip_carries_impls_and_flags() {
    // v29: the type export row carries its declared impl rows,
    // `IfaceMethod` its receiver-first signature + async flag, and
    // the program its `type_impls` declaration pairs.
    let mut p = sample();
    let point = p.interner.lookup("Point").unwrap();
    let shape = p.interner.lookup("Vec").unwrap();
    let obj_name = p.interner.intern("[interface] Vec");
    let obj = p.types.intern(RutType {
        name: obj_name,
        kind: TyKind::IfaceObj { iface_id: 0 },
    });
    assert_eq!(obj, TypeId::pack(7, 1), "a mint lands in the own block");
    // the receiver IS params[0]: the interface member's receiver is
    // its own object type
    p.ifaces[0].methods[0].params = vec![obj];
    p.ifaces[0].methods[0].is_async = true;
    p.type_impls.push((TypeId::pack(7, 0), 0));
    p.exports.type_blocks = vec![(7, own_rows(&p))];
    p.exports.type_exports.push(ExportedType {
        name: point,
        local: 0,
        is_generic: false,
        params: Vec::new(),
        scope: None,
        owner: None,
        impls: vec![obj],
        gated_origin: false,
        linkage: Linkage::Plain,
    });
    p.exports.ifaces.push(ExportedIface {
        local: 0,
        name: shape,
        generics: 0,
        methods: vec![IfaceMethod {
            name: sym::LEN,
            params: vec![obj],
            ret: TY_NIL,
            is_async: true,
        }],
    });
    p.exports.names = p.interner.clone();
    let q = decode(&encode(&p)).expect("decode");
    assert_eq!(q.type_impls, vec![(TypeId::pack(7, 0), 0)]);
    assert_eq!(q.exports.type_exports[0].impls, vec![obj]);
    // the receiver rides the signature: params[0] is the object row
    assert_eq!(
        q.ifaces[0].methods[0].params,
        vec![obj],
        "the receiver is params[0]"
    );
    assert!(q.exports.ifaces[0].methods[0].is_async);
    assert_eq!(q.exports, p.exports);
}

#[test]
fn linkage_round_trips_and_validates() {
    // v39: the linkage byte on both row kinds — intrinsic survives
    // encode → decode, and an unknown tag never decodes.
    let mut p = sample();
    let point = p.interner.lookup("Point").unwrap();
    let marker = p.interner.intern("marker");
    p.exports.funcs.push(ExportedFn {
        name: marker,
        params: vec![],
        ret: TY_NIL,
        local: 0,
        scope: None,
        is_async: false,
        host: None,
        type_params: 0,
        gated_origin: false,
        linkage: Linkage::Intrinsic,
    });
    p.exports.type_blocks = vec![(7, own_rows(&p))];
    p.exports.type_exports.push(ExportedType {
        name: point,
        local: 0,
        is_generic: false,
        params: Vec::new(),
        scope: None,
        owner: None,
        impls: Vec::new(),
        gated_origin: false,
        linkage: Linkage::Intrinsic,
    });
    p.exports.names = p.interner.clone();
    let q = decode(&encode(&p)).expect("decode");
    assert_eq!(q.exports.funcs[0].linkage, Linkage::Intrinsic);
    assert_eq!(q.exports.type_exports[0].linkage, Linkage::Intrinsic);
    // the bad-tag rejection (3, 255) is decode-internal: `Linkage::from_tag`
    // is crate-private (the shrink), and the decode gate refuses such
    // rows before the VM ever sees them
}

#[test]
fn decode_rejects_out_of_range_export_ids() {
    // a bad binary never reaches the VM: every export id is
    // validated against the tables the binary carries
    let mut p = sample();
    p.exports.funcs.push(ExportedFn {
        name: IdentId(99_999), // not interned in the name table
        params: vec![],
        ret: TY_I32,
        local: 0,
        scope: None,
        is_async: false,
        host: None,
        type_params: 0,
        gated_origin: false,
        linkage: Linkage::Plain,
    });
    assert!(decode(&encode(&p)).is_err(), "name id outside the interner");

    let mut p = sample();
    p.exports.ifaces.push(ExportedIface {
        local: 7, // the trait table carries one row
        name: p.interner.intern("Shape"),
        generics: 0,
        methods: vec![],
    });
    assert!(
        decode(&encode(&p)).is_err(),
        "iface local outside the iface table"
    );
}

#[test]
fn decode_bounds_every_type_export_local() {
    // F41: a type export's `local` names a row inside the carried
    // type block — a malformed row (past the end) refuses at decode;
    // the well-formed control decodes unchanged.
    let mut p = sample();
    let point = p.interner.lookup("Point").unwrap();
    p.exports.type_blocks = vec![(7, own_rows(&p))];
    p.exports.type_exports.push(ExportedType {
        name: point,
        local: 3, // the carried block holds exactly one row
        is_generic: false,
        params: Vec::new(),
        scope: None,
        owner: None,
        impls: Vec::new(),
        gated_origin: false,
        linkage: Linkage::Plain,
    });
    // the producer's law: the exports' names ARE the program's
    p.exports.names = p.interner.clone();
    let err = decode(&encode(&p)).expect_err("type export local past the carried types");
    assert!(
        err.contains("bad exported type `Point` (local 3 outside the carried types)"),
        "{err}"
    );

    // the guard: the same row at a lawful local decodes unchanged
    p.exports.type_exports[0].local = 0;
    let q = decode(&encode(&p)).expect("a well-formed export record decodes");
    assert_eq!(q.exports, p.exports);
}

#[test]
fn decode_accepts_a_boot_alias_export() {
    // `pub type Meters = i64;` exports a transparent alias whose
    // `local` is the shared boot id (8), not a row in the carried
    // block. The scoped row validates through the packed-id door.
    let mut p = sample();
    let meters = p.interner.intern("Meters");
    p.exports.type_blocks = vec![(7, own_rows(&p))];
    p.exports.type_exports.push(ExportedType {
        name: meters,
        local: rut_ir::types::TY_I64.as_bits(),
        is_generic: false,
        params: Vec::new(),
        scope: Some(rut_ir::id::BOOT_SCOPE),
        owner: None,
        impls: Vec::new(),
        gated_origin: false,
        linkage: Linkage::Plain,
    });
    p.exports.names = p.interner.clone();
    let q = decode(&encode(&p)).expect("a boot-scoped alias is a lawful type export");
    assert_eq!(q.exports, p.exports);
}

#[test]
fn decode_rejects_malformed_type_blocks() {
    // the carried blocks' structural law, on the wire: the boot table
    // is never carried, a scope mounts one block, and a scope beyond
    // the packed budget is unspellable — each is a decode error.
    let mut p = sample();
    p.exports.type_blocks = vec![(rut_ir::id::BOOT_SCOPE, own_rows(&p))];
    p.exports.names = p.interner.clone();
    let err = decode(&encode(&p)).expect_err("the boot table is never carried");
    assert!(
        err.contains("bad scope block (scope 0 is the shared boot table)"),
        "{err}"
    );

    let mut p = sample();
    let rows = own_rows(&p);
    p.exports.type_blocks = vec![(7, rows.clone()), (7, rows)];
    p.exports.names = p.interner.clone();
    let err = decode(&encode(&p)).expect_err("one block per scope, also on the wire");
    assert!(
        err.contains("bad scope block (scope 7 appears twice)"),
        "{err}"
    );
}

#[test]
fn decode_rejects_vtable_and_disposal_keys_outside_the_blocks() {
    // the program table's own ids obey the same block bounds: a
    // vtable row keyed to an unmounted scope (and one past its
    // block) refuses at decode; the lawful control decodes.
    let mut p = sample();
    p.iface_slots.push((0, 0));
    p.iface_slots.push((0, 1));
    let (mut vtables, disposal) = nested_shapes(&p);
    vtables[7][0][0] = Some(0);
    vtables[7][0][1] = Some(1);
    vtables.push(vec![vec![Some(0)]]); // scope 8: never mounted
    p.vtables = vtables;
    p.disposal_impls = disposal;
    let err = decode(&encode(&p)).expect_err("vtable key names no mounted block");
    assert!(
        err.contains(&format!(
            "bad vtable row: type id {} (no carried block for scope 8)",
            TypeId::pack(8, 0)
        )),
        "{err}"
    );

    let mut p = sample();
    let (vtables, mut disposal) = nested_shapes(&p);
    disposal[7][0] = Some(0);
    disposal[7].push(Some(1)); // local 1: past the own block's one row
    p.vtables = vtables;
    p.disposal_impls = disposal;
    let err = decode(&encode(&p)).expect_err("disposal key past the block");
    assert!(
        err.contains(&format!(
            "bad disposal row: type id {} (outside scope 7's block)",
            TypeId::pack(7, 1)
        )),
        "{err}"
    );
}
