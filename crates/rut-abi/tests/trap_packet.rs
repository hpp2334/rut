use rut_abi::packet::*;

fn put(bytes: &mut [u8], off: usize, v: u32) {
    bytes[off..off + 4].copy_from_slice(&v.to_le_bytes());
}

fn encode_sample() -> Vec<u8> {
    let site = TrapSiteRef {
        module: b"pkg/index.rut",
        span_start: 10,
        span_end: 20,
        line: 3,
        column: 5,
    };
    let frames = [
        TrapFrameRef {
            module: b"pkg/index.rut",
            line: 4,
            column: 1,
        },
        TrapFrameRef {
            module: b"pkg/util.rut",
            line: 9,
            column: 2,
        },
        TrapFrameRef {
            module: b"pkg/index.rut",
            line: 5,
            column: 7,
        },
    ];
    let mut out = vec![0u8; MAX_ENCODED_TRAP_PACKET_BYTES];
    let (n, truncated) = encode_trap_packet(
        TrapKind::NilDeref.as_u32(),
        Some(site),
        b"nil dereference",
        &frames,
        false,
        &mut out,
    )
    .expect("encodes");
    assert!(!truncated);
    out.truncate(n);
    out
}

#[test]
fn round_trip_site_deduped_modules_and_frames() {
    let bytes = encode_sample();
    assert_eq!(
        bytes.len(),
        48 + 2 * 8
            + (b"pkg/index.rut".len() + b"pkg/util.rut".len())
            + b"nil dereference".len()
            + 3 * 12
    );
    let packet = TrapPacket::decode(&bytes).expect("decodes");
    assert_eq!(packet.kind(), TrapKind::NilDeref);
    assert_eq!(packet.kind_raw(), TrapKind::NilDeref.as_u32());
    assert_eq!(packet.flags(), 0);
    assert!(!packet.truncated());
    assert_eq!(packet.message(), b"nil dereference");
    let site = packet.site().expect("site");
    assert_eq!(site.module, b"pkg/index.rut");
    assert_eq!(site.span_start, 10);
    assert_eq!(site.span_end, 20);
    assert_eq!(site.line, 3);
    assert_eq!(site.column, 5);
    assert_eq!(packet.frame_count(), 3);
    let frames: Vec<TrapFrameRef<'_>> = packet.frames().collect();
    assert_eq!(frames.len(), 3);
    assert_eq!(
        (frames[0].module, frames[0].line, frames[0].column),
        (&b"pkg/index.rut"[..], 4, 1)
    );
    assert_eq!(
        (frames[1].module, frames[1].line, frames[1].column),
        (&b"pkg/util.rut"[..], 9, 2)
    );
    assert_eq!(
        (frames[2].module, frames[2].line, frames[2].column),
        (&b"pkg/index.rut"[..], 5, 7)
    );
    assert!(packet.frame(3).is_none());
}

#[test]
fn round_trip_without_site_or_frames() {
    let mut out = vec![0u8; MAX_ENCODED_TRAP_PACKET_BYTES];
    let (n, truncated) = encode_trap_packet(
        TrapKind::Panic.as_u32(),
        None,
        b"boom",
        &[],
        false,
        &mut out,
    )
    .expect("encodes");
    assert!(!truncated);
    let packet = TrapPacket::decode(&out[..n]).expect("decodes");
    assert_eq!(packet.kind(), TrapKind::Panic);
    assert!(packet.site().is_none());
    assert_eq!(packet.message(), b"boom");
    assert_eq!(packet.frame_count(), 0);
    assert_eq!(packet.frames().count(), 0);
}

#[test]
fn message_bound_and_utf8_truncation() {
    // Exactly the 16 KiB bound is preserved without truncation.
    let exact = vec![b'a'; MAX_TRAP_MESSAGE_BYTES];
    let mut out = vec![0u8; MAX_ENCODED_TRAP_PACKET_BYTES];
    let (n, truncated) =
        encode_trap_packet(TrapKind::Panic.as_u32(), None, &exact, &[], false, &mut out)
            .expect("encodes");
    assert!(!truncated);
    let packet = TrapPacket::decode(&out[..n]).unwrap();
    assert!(!packet.truncated());
    assert_eq!(packet.message().len(), MAX_TRAP_MESSAGE_BYTES);

    // A multi-byte codepoint straddling the cap is dropped whole.
    let mut long = vec![b'a'; MAX_TRAP_MESSAGE_BYTES - 1];
    long.extend_from_slice("😀".as_bytes());
    long.extend_from_slice(b"tail");
    let (n, truncated) =
        encode_trap_packet(TrapKind::Panic.as_u32(), None, &long, &[], false, &mut out)
            .expect("encodes");
    assert!(truncated);
    let packet = TrapPacket::decode(&out[..n]).unwrap();
    assert!(packet.truncated());
    assert!(packet.message().len() <= MAX_TRAP_MESSAGE_BYTES);
    assert!(std::str::from_utf8(packet.message()).is_ok());
    assert_eq!(packet.message().len(), MAX_TRAP_MESSAGE_BYTES - 1);
}

#[test]
fn frame_bound_keeps_first_64_and_drops_trailing() {
    let frames: Vec<TrapFrameRef<'_>> = (0..70u32)
        .map(|i| TrapFrameRef {
            module: b"app",
            line: i,
            column: i + 1,
        })
        .collect();
    let mut out = vec![0u8; MAX_ENCODED_TRAP_PACKET_BYTES];
    let (n, truncated) = encode_trap_packet(
        TrapKind::Invalid.as_u32(),
        None,
        b"x",
        &frames,
        false,
        &mut out,
    )
    .expect("encodes");
    assert!(truncated);
    let packet = TrapPacket::decode(&out[..n]).unwrap();
    assert!(packet.truncated());
    assert_eq!(packet.frame_count(), MAX_TRAP_FRAMES);
    let last = packet.frame(63).unwrap();
    assert_eq!((last.module, last.line, last.column), (&b"app"[..], 63, 64));
    assert!(packet.frame(64).is_none());
}

#[test]
fn module_paths_clamp_to_512_utf8_bytes() {
    let mut long = vec![b'm'; 511];
    long.extend_from_slice("é".as_bytes());
    long.extend_from_slice(b"tail");
    let site = TrapSiteRef {
        module: &long,
        span_start: 1,
        span_end: 2,
        line: 3,
        column: 4,
    };
    let frames = [TrapFrameRef {
        module: &long,
        line: 5,
        column: 6,
    }];
    let mut out = vec![0u8; MAX_ENCODED_TRAP_PACKET_BYTES];
    let (n, truncated) = encode_trap_packet(
        TrapKind::Invalid.as_u32(),
        Some(site),
        b"m",
        &frames,
        false,
        &mut out,
    )
    .expect("encodes");
    assert!(truncated);
    let packet = TrapPacket::decode(&out[..n]).unwrap();
    assert!(packet.truncated());
    let got_site = packet.site().unwrap();
    assert!(got_site.module.len() <= MAX_TRAP_MODULE_BYTES);
    assert!(std::str::from_utf8(got_site.module).is_ok());
    let got_frame = packet.frame(0).unwrap();
    assert_eq!(got_frame.module, got_site.module);
}

#[test]
fn output_cap_drops_trailing_frames_and_marks_truncated() {
    let frames: Vec<TrapFrameRef<'_>> = (0..10u32)
        .map(|i| TrapFrameRef {
            module: b"x",
            line: i,
            column: 0,
        })
        .collect();
    let mut out = vec![0u8; 100];
    let (n, truncated) = encode_trap_packet(
        TrapKind::Invalid.as_u32(),
        None,
        b"",
        &frames,
        false,
        &mut out,
    )
    .expect("encodes");
    assert!(truncated);
    assert!(n <= 100);
    let packet = TrapPacket::decode(&out[..n]).unwrap();
    assert!(packet.truncated());
    assert!(packet.frame_count() < 10);
    for i in 0..packet.frame_count() {
        let f = packet.frame(i).unwrap();
        assert_eq!(f.line, i as u32);
    }
}

#[test]
fn already_truncated_flag_is_preserved() {
    let mut out = vec![0u8; MAX_ENCODED_TRAP_PACKET_BYTES];
    let (n, truncated) = encode_trap_packet(
        TrapKind::Invalid.as_u32(),
        None,
        b"tiny",
        &[],
        true,
        &mut out,
    )
    .expect("encodes");
    assert!(truncated);
    let packet = TrapPacket::decode(&out[..n]).unwrap();
    assert!(packet.truncated());
    assert_eq!(packet.flags(), TRAP_FLAG_TRUNCATED);
}

#[test]
fn malformed_packets_are_rejected() {
    let good = encode_sample();
    assert!(TrapPacket::decode(&good).is_some());

    // Too short and oversized packets.
    assert!(TrapPacket::decode(&good[..TRAP_PACKET_HEADER_BYTES - 1]).is_none());
    let mut too_big = good.clone();
    too_big.resize(MAX_TRAP_PACKET_BYTES + 1, 0);
    assert!(TrapPacket::decode(&too_big).is_none());

    // Trailing byte / length mismatch.
    let mut trailing = good.clone();
    trailing.push(0);
    assert!(TrapPacket::decode(&trailing).is_none());
    assert!(TrapPacket::decode(&good[..good.len() - 1]).is_none());

    // Unknown flag bit, bad site_present, out-of-range site module.
    let mut bad = good.clone();
    put(&mut bad, 4, 2);
    assert!(TrapPacket::decode(&bad).is_none());
    let mut bad = good.clone();
    put(&mut bad, 8, 2);
    assert!(TrapPacket::decode(&bad).is_none());
    let mut bad = good.clone();
    put(&mut bad, 12, 99);
    assert!(TrapPacket::decode(&bad).is_none());

    // Malformed header counts/lengths.
    for (off, value) in [
        (32, (MAX_TRAP_MESSAGE_BYTES + 1) as u32),
        (36, (MAX_TRAP_MODULES + 1) as u32),
        (44, (MAX_TRAP_FRAMES + 1) as u32),
        (40, u32::MAX),
    ] {
        let mut bad = good.clone();
        put(&mut bad, off, value);
        assert!(
            TrapPacket::decode(&bad).is_none(),
            "off {off} value {value}"
        );
    }

    // Module table entry out of bounds / too long.
    let mut bad = good.clone();
    put(
        &mut bad,
        TRAP_PACKET_HEADER_BYTES + 4,
        (MAX_TRAP_MODULE_BYTES + 1) as u32,
    );
    assert!(TrapPacket::decode(&bad).is_none());
    let mut bad = good.clone();
    put(&mut bad, TRAP_PACKET_HEADER_BYTES, 10_000);
    assert!(TrapPacket::decode(&bad).is_none());

    // Frame references an unknown module index.
    let module_count = u32::from_le_bytes(good[36..40].try_into().unwrap()) as usize;
    let module_bytes_len = u32::from_le_bytes(good[40..44].try_into().unwrap()) as usize;
    let msg_len = u32::from_le_bytes(good[32..36].try_into().unwrap()) as usize;
    let frames_start = TRAP_PACKET_HEADER_BYTES
        + module_count * TRAP_MODULE_ENTRY_BYTES
        + module_bytes_len
        + msg_len;
    let mut bad = good.clone();
    put(&mut bad, frames_start, 99);
    assert!(TrapPacket::decode(&bad).is_none());

    // Invalid UTF-8 in the message.
    let mut bad = good.clone();
    let msg_start =
        TRAP_PACKET_HEADER_BYTES + module_count * TRAP_MODULE_ENTRY_BYTES + module_bytes_len;
    bad[msg_start] = 0xff;
    assert!(TrapPacket::decode(&bad).is_none());
}
