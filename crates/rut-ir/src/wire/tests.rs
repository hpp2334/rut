//! The wire's round-trip tests — the pure-move pin.

use super::{decode, encode};
use crate::program::{FuncCode, IfaceDesc, IfaceMethod, Program};
use crate::surface::{SurfaceConst, SurfaceFn, SurfaceIface, SurfaceLinkage, SurfaceType};
use crate::sym::{self, IdentId};
use crate::types::{FieldInfo, FieldVis, RutType, TyKind, TypeTable};
use crate::types::{TY_ERR, TY_F64, TY_I32, TY_NIL, TY_STR};

fn sample() -> Program {
    let mut p = Program {
        name: "app:demo".into(),
        scope: 7,
        types: TypeTable::boot(),
        ..Program::default()
    };
    let point = p.interner.intern("Point");
    let x = p.interner.intern("x");
    let vid = p.interner.intern("Vec");
    let main = p.interner.intern("main");
    p.types.types.push(RutType {
        name: point,
        kind: TyKind::Data {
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
            name: sym::ITERATE,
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
    p.exports.push((main, 0));
    p
}

#[test]
fn encode_decode_round_trips_names_and_ids() {
    let p = sample();
    let bytes = encode(&p);
    let q = decode(&bytes).expect("decode");
    assert_eq!(q.funcs.len(), 1);
    assert_eq!(q.name_of(q.funcs[0].name), "main");
    assert_eq!(q.name_of(q.exports[0].0), "main");
    assert_eq!(q.type_name(TY_STR), "str");
    let data = &q.types.types[q.types.dense(boot_len()) as usize];
    assert_eq!(q.name_of(data.name), "Point");
    if let TyKind::Data { fields } = &data.kind {
        assert_eq!(q.name_of(fields[0].name), "x");
        assert_eq!(q.name_of(fields[1].name), "Vec");
    } else {
        panic!("expected a record");
    }
    assert_eq!(q.ifaces[0].methods[0].name, sym::ITERATE);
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
    let row = p.types.types.len() as u32;
    p.types.types.push(RutType {
        name,
        kind: TyKind::Map {
            key: TY_STR,
            val: TY_I32,
        },
    });
    let q = decode(&encode(&p)).expect("decode");
    let dense = q.types.dense(row) as usize;
    assert_eq!(
        q.types.types[dense].kind,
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
fn surface_round_trips_row_for_row() {
    // v16: `Program.surface` is on the wire — decode(encode(p)).surface
    // == p.surface, every row, both ABI lists, ambient bits included
    let mut p = sample();
    let double = p.interner.intern("double");
    let sleep = p.interner.intern("sleep");
    let pi = p.interner.intern("PI");
    let area = p.interner.intern("area");
    let point = p.interner.lookup("Point").unwrap();
    let shape = p.interner.lookup("Vec").unwrap();
    p.surface.funcs.push(SurfaceFn {
        name: double,
        params: vec![TY_I32],
        ret: TY_I32,
        local: 0,
        scope: None,
        is_async: false,
        host: None,
        type_params: 0,
        gated_origin: false,
        linkage: SurfaceLinkage::Plain,
    });
    // a host row: the async lane + the registration name (decl and
    // native modules only)
    p.surface.funcs.push(SurfaceFn {
        name: sleep,
        params: vec![],
        ret: TY_NIL,
        local: 0,
        scope: None,
        is_async: true,
        host: Some(p.interner.intern("rt::sleep")),
        type_params: 0,
        gated_origin: false,
        linkage: SurfaceLinkage::Host,
    });
    p.surface.consts.push(SurfaceConst {
        name: pi,
        ty: TY_F64,
        bits: 3.5f64.to_bits(),
    });
    // the carried non-boot descriptors: exactly the Point block
    p.surface.types = p.types.types[boot_len() as usize..].to_vec();
    p.surface.scope_blocks.push((7, 0));
    p.surface.type_exports.push(SurfaceType {
        name: point,
        local: 0,
        is_generic: false,
        params: Vec::new(),
        scope: None,
        owner: None,
        impls: Vec::new(),
        gated_origin: false,
        linkage: SurfaceLinkage::Plain,
    });
    p.surface.ifaces.push(SurfaceIface {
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
    // program interner — `Surface::names`): the surface's names ARE
    // the program's
    p.surface.names = p.interner.clone();

    let bytes = encode(&p);
    let q = decode(&bytes).expect("decode");
    assert_eq!(q.surface, p.surface);
    // the decoded surface shares the program's rebuilt interner —
    // its names are ids into the one table, like the compiler's
    assert_eq!(q.surface.names, q.interner);
}

#[test]
fn wire_roundtrip_carries_impls_and_flags() {
    // v29: the surface type row carries its declared impl rows,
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
    let obj_packed = crate::id::pack(7, obj - boot_len());
    // the receiver IS params[0]: the interface member's receiver is
    // its own object type
    p.ifaces[0].methods[0].params = vec![obj_packed];
    p.ifaces[0].methods[0].is_async = true;
    p.type_impls.push((crate::id::pack(7, 0), 0));
    p.surface.types = p.types.types[boot_len() as usize..].to_vec();
    p.surface.scope_blocks.push((7, 0));
    p.surface.type_exports.push(SurfaceType {
        name: point,
        local: 0,
        is_generic: false,
        params: Vec::new(),
        scope: None,
        owner: None,
        impls: vec![obj_packed],
        gated_origin: false,
        linkage: SurfaceLinkage::Plain,
    });
    p.surface.ifaces.push(SurfaceIface {
        local: 0,
        name: shape,
        generics: 0,
        methods: vec![IfaceMethod {
            name: sym::ITERATE,
            params: vec![obj_packed],
            ret: TY_NIL,
            is_async: true,
        }],
    });
    p.surface.names = p.interner.clone();
    let q = decode(&encode(&p)).expect("decode");
    assert_eq!(q.type_impls, vec![(crate::id::pack(7, 0), 0)]);
    assert_eq!(q.surface.type_exports[0].impls, vec![obj_packed]);
    // the receiver rides the signature: params[0] is the object row
    assert_eq!(
        q.ifaces[0].methods[0].params,
        vec![obj_packed],
        "the receiver is params[0]"
    );
    assert!(q.surface.ifaces[0].methods[0].is_async);
    assert_eq!(q.surface, p.surface);
}

#[test]
fn surface_linkage_round_trips_and_validates() {
    // v39: the linkage byte on both row kinds — intrinsic survives
    // encode → decode, and an unknown tag never decodes.
    let mut p = sample();
    let point = p.interner.lookup("Point").unwrap();
    let marker = p.interner.intern("marker");
    p.surface.funcs.push(SurfaceFn {
        name: marker,
        params: vec![],
        ret: TY_NIL,
        local: 0,
        scope: None,
        is_async: false,
        host: None,
        type_params: 0,
        gated_origin: false,
        linkage: SurfaceLinkage::Intrinsic,
    });
    p.surface.types = p.types.types[boot_len() as usize..].to_vec();
    p.surface.scope_blocks.push((7, 0));
    p.surface.type_exports.push(SurfaceType {
        name: point,
        local: 0,
        is_generic: false,
        params: Vec::new(),
        scope: None,
        owner: None,
        impls: Vec::new(),
        gated_origin: false,
        linkage: SurfaceLinkage::Intrinsic,
    });
    p.surface.names = p.interner.clone();
    let q = decode(&encode(&p)).expect("decode");
    assert_eq!(q.surface.funcs[0].linkage, SurfaceLinkage::Intrinsic);
    assert_eq!(q.surface.type_exports[0].linkage, SurfaceLinkage::Intrinsic);
    assert!(SurfaceLinkage::from_tag(3).is_none());
    assert!(SurfaceLinkage::from_tag(255).is_none());
}

#[test]
fn decode_rejects_out_of_range_surface_ids() {
    // a bad binary never reaches the VM: every surface id is
    // validated against the tables the binary carries
    let mut p = sample();
    p.surface.funcs.push(SurfaceFn {
        name: IdentId(99_999), // not interned in the name table
        params: vec![],
        ret: TY_I32,
        local: 0,
        scope: None,
        is_async: false,
        host: None,
        type_params: 0,
        gated_origin: false,
        linkage: SurfaceLinkage::Plain,
    });
    assert!(decode(&encode(&p)).is_err(), "name id outside the interner");

    let mut p = sample();
    p.surface.ifaces.push(SurfaceIface {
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
    p.surface.types = p.types.types[boot_len() as usize..].to_vec();
    p.surface.scope_blocks.push((7, 0));
    p.surface.type_exports.push(SurfaceType {
        name: point,
        local: 3, // the carried block holds exactly one row
        is_generic: false,
        params: Vec::new(),
        scope: None,
        owner: None,
        impls: Vec::new(),
        gated_origin: false,
        linkage: SurfaceLinkage::Plain,
    });
    // the producer's law: the surface's names ARE the program's
    p.surface.names = p.interner.clone();
    let err = decode(&encode(&p)).expect_err("type export local past the carried types");
    assert!(
        err.contains("bad surface type export `Point` (local 3 outside the carried types)"),
        "{err}"
    );

    // the guard: the same row at a lawful local decodes unchanged
    p.surface.type_exports[0].local = 0;
    let q = decode(&encode(&p)).expect("a well-formed surface decodes");
    assert_eq!(q.surface, p.surface);
}

#[test]
fn decode_accepts_a_boot_scoped_alias_export() {
    // `pub type Meters = i64;` exports a transparent alias whose
    // `local` is the shared boot id (8), not a row in the carried
    // block. The scoped row validates through the packed-id door.
    let mut p = sample();
    let meters = p.interner.intern("Meters");
    p.surface.types = p.types.types[boot_len() as usize..].to_vec();
    p.surface.type_exports.push(SurfaceType {
        name: meters,
        local: crate::types::TY_I64,
        is_generic: false,
        params: Vec::new(),
        scope: Some(crate::id::BOOT_SCOPE),
        owner: None,
        impls: Vec::new(),
        gated_origin: false,
        linkage: SurfaceLinkage::Plain,
    });
    p.surface.names = p.interner.clone();
    let q = decode(&encode(&p)).expect("a boot-scoped alias is a lawful type export");
    assert_eq!(q.surface, p.surface);
}

fn boot_len() -> u32 {
    TypeTable::boot().types.len() as u32
}
