use rut_abi::hash::*;
use rut_abi::packet::*;
use rut_abi::shape::*;

#[test]
fn booleans_and_leaf_ids_match_boot_rows() {
    assert_eq!(BOOT_LEN, 30);
    assert_eq!(LEAF_TABLE.len(), 30);
    for (i, leaf) in LEAF_TABLE.iter().enumerate() {
        assert_eq!(leaf.id().as_bits(), i as u32);
        assert_eq!(LeafId::from_id(TypeId::from_bits(i as u32)), Some(*leaf));
    }
    assert_eq!(TY_NIL.as_bits(), 0);
    assert_eq!(TY_UINT8.as_bits(), 1);
    assert_eq!(TY_UINT16.as_bits(), 2);
    assert_eq!(TY_UINT32.as_bits(), 3);
    assert_eq!(TY_UINT64.as_bits(), 4);
    assert_eq!(TY_INT8.as_bits(), 5);
    assert_eq!(TY_INT16.as_bits(), 6);
    assert_eq!(TY_INT32.as_bits(), 7);
    assert_eq!(TY_INT64.as_bits(), 8);
    assert_eq!(TY_FLOAT32.as_bits(), 9);
    assert_eq!(TY_FLOAT64.as_bits(), 10);
    assert_eq!(TY_BOOLEAN.as_bits(), 11);
    assert_eq!(TY_STRING.as_bits(), 12);
    assert_eq!(TY_OPAQUE.as_bits(), 13);
    assert_eq!(TY_BYTES.as_bits(), 14);
    assert_eq!(TY_OPT_STRING.as_bits(), 15);
    assert_eq!(TY_OPT_BYTES.as_bits(), 16);
    assert_eq!(TY_OPT_OPAQUE.as_bits(), 17);
    assert_eq!(TY_ERR.as_bits(), 18);
    assert_eq!(TY_OPT_UINT8.as_bits(), 19);
    assert_eq!(TY_OPT_UINT16.as_bits(), 20);
    assert_eq!(TY_OPT_UINT32.as_bits(), 21);
    assert_eq!(TY_OPT_UINT64.as_bits(), 22);
    assert_eq!(TY_OPT_INT8.as_bits(), 23);
    assert_eq!(TY_OPT_INT16.as_bits(), 24);
    assert_eq!(TY_OPT_INT32.as_bits(), 25);
    assert_eq!(TY_OPT_INT64.as_bits(), 26);
    assert_eq!(TY_OPT_FLOAT32.as_bits(), 27);
    assert_eq!(TY_OPT_FLOAT64.as_bits(), 28);
    assert_eq!(TY_OPT_BOOLEAN.as_bits(), 29);
    assert_eq!(LeafId::String.id(), TY_STRING);
    assert_eq!(LeafId::Boolean.id(), TY_BOOLEAN);
    assert_eq!(LeafId::Int8.id(), TY_INT8);
    assert_eq!(LeafId::Uint64.id(), TY_UINT64);
    assert_eq!(LeafId::Float64.id(), TY_FLOAT64);
    assert_eq!(LeafId::OptString.id(), TY_OPT_STRING);
    assert_eq!(LeafId::OptBoolean.id(), TY_OPT_BOOLEAN);
    assert_eq!(LeafId::OptFloat64.id(), TY_OPT_FLOAT64);
    assert_eq!(opt_row(TY_INT32), Some(TY_OPT_INT32));
    assert_eq!(opt_row(TY_OPAQUE), Some(TY_OPT_OPAQUE));
    assert_eq!(opt_row(TY_NIL), None);
    assert_eq!(CROSSING_ELEMS.len(), 14);
    assert_eq!(OPT_ROWS.len(), 14);
    assert!(LeafId::Int32.is_crossing());
    assert!(!LeafId::OptInt32.is_crossing());
}

#[test]
fn shape_constructors_wire_and_roundtrip() {
    let s = Shape::tuple(&[Shape::elem(TY_INT32), Shape::opt(Shape::elem(TY_INT64))]);
    assert_eq!(
        s.nodes(),
        &[
            Node::Tuple(2),
            Node::Elem(TY_INT32),
            Node::Opt,
            Node::Elem(TY_INT64)
        ]
    );
    assert_eq!(s.len(), 4);
    let (buf, n) = s.to_bytes();
    assert_eq!(Shape::from_bytes(&buf[..n]), Some(s));
    assert_eq!(Shape::elem(TY_STRING).nodes(), &[Node::Elem(TY_STRING)]);
    let f = Shape::future(Shape::elem(TY_BOOLEAN));
    assert!(f.is_future());
    assert_eq!(f.nodes()[0], Node::Future);
    // Opt is one level deep / no ?nil (const-eval panics are covered by
    // compile-time rules; valid shapes stay constructible).
    let inner = Shape::opt(Shape::elem(TY_INT32));
    assert_eq!(inner.nodes().len(), 2);
}

#[test]
fn shape_array_and_map_constructors_wire_and_roundtrip() {
    let arr = Shape::array(Shape::elem(TY_STRING));
    assert_eq!(arr.nodes(), &[Node::Array, Node::Elem(TY_STRING)]);
    assert_eq!(arr.len(), 2);
    let (buf, n) = arr.to_bytes();
    assert_eq!(&buf[..n], &[4, 0, 12, 0, 0, 0]);
    assert_eq!(Shape::from_bytes(&buf[..n]), Some(arr));

    let map = Shape::map(Shape::elem(TY_STRING), Shape::elem(TY_INT32));
    assert_eq!(
        map.nodes(),
        &[Node::Map, Node::Elem(TY_STRING), Node::Elem(TY_INT32)]
    );
    assert_eq!(map.len(), 3);
    let (buf, n) = map.to_bytes();
    assert_eq!(&buf[..n], &[5, 0, 12, 0, 0, 0, 0, 7, 0, 0, 0]);
    assert_eq!(Shape::from_bytes(&buf[..n]), Some(map));

    let nested = Shape::tuple(&[
        Shape::array(Shape::map(Shape::elem(TY_STRING), Shape::elem(TY_INT32))),
        Shape::opt(Shape::array(Shape::elem(TY_BYTES))),
        Shape::map(Shape::elem(TY_UINT8), Shape::array(Shape::elem(TY_STRING))),
    ]);
    assert_eq!(nested.len(), 1 + 4 + 3 + 4);
    let (buf, n) = nested.to_bytes();
    assert_eq!(Shape::from_bytes(&buf[..n]), Some(nested));

    // Every admitted map-key leaf (integer primitives, boolean, string,
    // bytes) is accepted.
    for key in [
        TY_UINT8, TY_UINT16, TY_UINT32, TY_UINT64, TY_INT8, TY_INT16, TY_INT32, TY_INT64,
        TY_BOOLEAN, TY_STRING, TY_BYTES,
    ] {
        let m = Shape::map(Shape::elem(key), Shape::elem(TY_STRING));
        assert_eq!(m.nodes()[0], Node::Map);
        assert_eq!(m.nodes()[1], Node::Elem(key));
        let (buf, n) = m.to_bytes();
        assert_eq!(Shape::from_bytes(&buf[..n]), Some(m));
    }

    // Opt over array/map stays one level deep and roundtrips.
    let opt_arr = Shape::opt(Shape::array(Shape::elem(TY_STRING)));
    assert_eq!(opt_arr.nodes()[0], Node::Opt);
    let (buf, n) = opt_arr.to_bytes();
    assert_eq!(Shape::from_bytes(&buf[..n]), Some(opt_arr));
    let opt_map = Shape::opt(Shape::map(Shape::elem(TY_STRING), Shape::elem(TY_INT32)));
    assert_eq!(opt_map.nodes()[0], Node::Opt);
    let (buf, n) = opt_map.to_bytes();
    assert_eq!(Shape::from_bytes(&buf[..n]), Some(opt_map));

    // Unknown node tags are refused by the wire decoder.
    assert_eq!(Shape::from_bytes(&[6]), None);
    assert_eq!(Shape::from_bytes(&[4, 6]), None);

    // Shape cap: 16 nodes fit, 17 panic.
    let mut fits = Shape::elem(TY_INT32);
    for _ in 0..15 {
        fits = Shape::array(fits);
    }
    assert_eq!(fits.len(), 16);
    let (buf, n) = fits.to_bytes();
    assert_eq!(Shape::from_bytes(&buf[..n]), Some(fits));
    let overflow = std::panic::catch_unwind(|| Shape::array(fits));
    assert!(overflow.is_err());
    let mut value = Shape::elem(TY_INT32);
    for _ in 0..13 {
        value = Shape::array(value);
    }
    let map_fits = Shape::map(Shape::elem(TY_STRING), value);
    assert_eq!(map_fits.len(), 16);
    let overflow = std::panic::catch_unwind(|| Shape::map(Shape::elem(TY_STRING), fits));
    assert!(overflow.is_err());
}

#[test]
fn trap_kinds_have_exact_discriminants() {
    let expected = [
        (0, TrapKind::OutOfFuel, "OutOfFuel"),
        (1, TrapKind::OutOfMemory, "OutOfMemory"),
        (2, TrapKind::Interrupted, "Interrupted"),
        (3, TrapKind::Overflow, "Overflow"),
        (4, TrapKind::DivByZero, "DivByZero"),
        (5, TrapKind::IndexOutOfBounds, "IndexOutOfBounds"),
        (6, TrapKind::Panic, "Panic"),
        (7, TrapKind::BadUnbox, "BadUnbox"),
        (8, TrapKind::Invalid, "Invalid"),
        (9, TrapKind::NilDeref, "NilDeref"),
        (10, TrapKind::UnwakeablePending, "UnwakeablePending"),
        (11, TrapKind::Busy, "Busy"),
        (12, TrapKind::Cancelled, "Cancelled"),
        (13, TrapKind::InvalidPacket, "InvalidPacket"),
        (14, TrapKind::ProviderProtocol, "ProviderProtocol"),
        (15, TrapKind::ProviderResetRequired, "ProviderResetRequired"),
        (16, TrapKind::ShadowStackOverflow, "ShadowStackOverflow"),
        (17, TrapKind::EmptyRace, "EmptyRace"),
    ];
    for (raw, kind, name) in expected {
        assert_eq!(kind.as_u32(), raw);
        assert_eq!(TrapKind::from_u32(raw), kind);
        assert_eq!(kind.name(), name);
    }
    assert_eq!(TrapKind::from_u32(999), TrapKind::Invalid);
}

#[test]
fn trap_packet_layout_and_bounds() {
    assert_eq!(TRAP_PACKET_HEADER_BYTES, 48);
    assert_eq!(MAX_TRAP_MESSAGE_BYTES, 16384);
    assert_eq!(MAX_TRAP_FRAMES, 64);
    assert_eq!(MAX_TRAP_MODULE_BYTES, 512);
    assert_eq!(MAX_TRAP_MODULES, 65);
    assert_eq!(MAX_ENCODED_TRAP_PACKET_BYTES, 51000);
    const { assert!(MAX_ENCODED_TRAP_PACKET_BYTES < MAX_TRAP_PACKET_BYTES) };

    let mut out = vec![0u8; MAX_ENCODED_TRAP_PACKET_BYTES];
    let msg = "héllo";
    let site = Some(TrapSiteRef {
        module: b"app",
        span_start: 10,
        span_end: 20,
        line: 3,
        column: 5,
    });
    let frames: Vec<TrapFrameRef<'_>> = (0..80)
        .map(|i| TrapFrameRef {
            module: b"app",
            line: i,
            column: i + 1,
        })
        .collect();
    let (n, trunc) = encode_trap_packet(
        TrapKind::Invalid as u32,
        site,
        msg.as_bytes(),
        &frames,
        false,
        &mut out,
    )
    .unwrap();
    assert!(trunc);
    assert_eq!(n, 48 + 8 + 3 + msg.len() + 64 * 12);
    let decoded = TrapPacket::decode(&out[..n]).unwrap();
    assert_eq!(decoded.kind(), TrapKind::Invalid);
    assert!(decoded.truncated());
    let decoded_site = decoded.site().unwrap();
    assert_eq!(decoded_site.module, b"app");
    assert_eq!(decoded_site.span_start, 10);
    assert_eq!(decoded_site.span_end, 20);
    assert_eq!(decoded_site.line, 3);
    assert_eq!(decoded_site.column, 5);
    assert_eq!(decoded.message(), msg.as_bytes());
    assert_eq!(decoded.frame_count(), 64);
    let f0 = decoded.frame(0).unwrap();
    assert_eq!((f0.module, f0.line, f0.column), (&b"app"[..], 0, 1));

    // Long UTF-8 message truncates on a codepoint boundary.
    let long = "😀".repeat(5000);
    let (n, trunc) = encode_trap_packet(
        TrapKind::Panic as u32,
        None,
        long.as_bytes(),
        &[],
        false,
        &mut out,
    )
    .unwrap();
    assert!(trunc);
    let decoded = TrapPacket::decode(&out[..n]).unwrap();
    assert!(decoded.message().len() <= 16384);
    assert!(std::str::from_utf8(decoded.message()).is_ok());
    // unknown kind decodes as Invalid (layout preserves raw)
    let mut raw = [0u8; 48];
    raw[0..4].copy_from_slice(&99u32.to_le_bytes());
    let d2 = TrapPacket::decode(&raw[..]).unwrap();
    assert_eq!(d2.kind_raw(), 99);
    assert_eq!(d2.kind(), TrapKind::Invalid);
}

#[test]
fn packet_header_and_result_block_framing() {
    let h = PacketHeader::new(RutPacketStatus::Ok, 12, 2);
    let mut buf = vec![0u8; PACKET_HEADER_BYTES + 2 * 4 + 12];
    h.encode(&mut buf).unwrap();
    let d = PacketHeader::decode(&buf).unwrap();
    assert_eq!(d, h);
    assert_eq!(d.total_len(), Some(buf.len()));
    assert!(d.matches_len(buf.len()));
    // reserved must be zero, magic/version/status checked
    let mut bad = buf.clone();
    bad[20] = 1;
    assert!(PacketHeader::decode(&bad).is_none());
    let mut bad_status = buf.clone();
    bad_status[8] = 7;
    assert!(PacketHeader::decode(&bad_status).is_none());

    let r = ResultBlockHeader::new(ProviderResultStatus::Failed, 64);
    let mut rb = vec![0u8; 16];
    r.encode(&mut rb).unwrap();
    assert_eq!(ResultBlockHeader::decode(&rb), Some(r));
    assert_eq!(r.total_len(), Some(80));
    let mut bad = rb.clone();
    bad[4] = 1;
    assert!(ResultBlockHeader::decode(&bad).is_none());
    assert_eq!(ProviderResultStatus::from_u32(3), None);
}

#[test]
fn hash_helpers_are_deterministic() {
    assert_eq!(fnv1a64(b"rut"), fnv1a64_str(FNV_OFFSET_BASIS, "rut"));
    assert_ne!(fnv1a64(b"a"), fnv1a64(b"b"));
    assert_eq!(
        hash_bytes(FNV_OFFSET_BASIS, b"x"),
        fnv1a64_extend(fnv1a64_u32(FNV_OFFSET_BASIS, 1), b"x")
    );
}
