#![cfg(not(target_arch = "wasm32"))]

//! Component SDK outcome encoding: the WIT `outcome` fields over the shared
//! value codec (normalized payload with provider-local opaque `refs`), trap
//! payloads and descriptor framing from the one row table.

use rut_abi::packet::{ProviderResultStatus, TrapKind, TrapPacket};
use rut_abi::provider::{encode_descriptor, row_hash, DescriptorRow, RowSpec};
use rut_abi::shape::{Shape, TY_BYTES, TY_INT32, TY_OPAQUE, TY_STRING};
use rut_provider::codec::parse_shape;
use rut_provider::{
    async_row, component_outcome_from_result, describe_payload, encode_outcome, opaque, provider,
    sync_row, Cursor, Opaque, RowOutcome, RutArrayHandle, RutBytesHandle, RutMapHandle,
    RutStringHandle, Trap, Wire,
};

fn add_one(x: i32) -> RowOutcome<i32> {
    RowOutcome::Ok(x + 1)
}

fn store_new() -> RowOutcome<Opaque> {
    RowOutcome::Ok(opaque())
}

fn async_echo(x: i32) -> RowOutcome<i32> {
    RowOutcome::Ok(x + 2)
}

provider!(
    package = "component_sdk_test",
    rows = [
        sync_row!(module = "index.rut", add_one: (int32) -> int32),
        sync_row!(module = "index.rut", store_new: () -> opaque),
        async_row!(module = "index.rut", async_echo: (int32) -> int32),
    ]
);

#[test]
fn component_descriptor_matches_shared_framing() {
    let payload = describe_payload("component_sdk_test", RUT_PROVIDER_ROWS).expect("descriptor");
    let i32_shape = Shape::elem(TY_INT32);
    let opaque_shape = Shape::elem(TY_OPAQUE);
    let i32s = [i32_shape];
    let empty: [Shape; 0] = [];
    let rows = vec![
        DescriptorRow {
            row_hash: row_hash(&RowSpec {
                package_name: "component_sdk_test",
                module_path: "index.rut",
                leaf: "add_one",
                type_params: 0,
                params: &i32s,
                ret: i32_shape,
                is_async: false,
            }),
            type_params: 0,
            params: &i32s,
            ret: i32_shape,
            is_async: false,
        },
        DescriptorRow {
            row_hash: row_hash(&RowSpec {
                package_name: "component_sdk_test",
                module_path: "index.rut",
                leaf: "store_new",
                type_params: 0,
                params: &empty,
                ret: opaque_shape,
                is_async: false,
            }),
            type_params: 0,
            params: &empty,
            ret: opaque_shape,
            is_async: false,
        },
        DescriptorRow {
            row_hash: row_hash(&RowSpec {
                package_name: "component_sdk_test",
                module_path: "index.rut",
                leaf: "async_echo",
                type_params: 0,
                params: &i32s,
                ret: i32_shape,
                is_async: true,
            }),
            type_params: 0,
            params: &i32s,
            ret: i32_shape,
            is_async: true,
        },
    ];
    let mut expected = vec![0u8; 1024];
    let n = encode_descriptor("component_sdk_test", &rows, &mut expected).unwrap();
    assert_eq!(payload, expected[..n]);
}

#[test]
fn component_outcome_ok_payload_normalizes_opaque_refs() {
    let outcome = component_outcome_from_result(
        Shape::elem(TY_INT32),
        encode_outcome::<i32>(RowOutcome::Ok(42)),
    );
    assert_eq!(outcome.status, ProviderResultStatus::Ok as u8);
    assert!(outcome.refs.is_empty());
    assert_eq!(outcome.payload, 42i32.to_le_bytes());

    let outcome = component_outcome_from_result(
        Shape::elem(TY_OPAQUE),
        encode_outcome::<Opaque>(RowOutcome::Ok(Opaque(7))),
    );
    assert_eq!(outcome.status, ProviderResultStatus::Ok as u8);
    assert_eq!(outcome.refs, vec![7]);
    assert!(outcome.payload.is_empty());

    let opt_shape = Shape::opt(Shape::elem(TY_OPAQUE));
    let outcome = component_outcome_from_result(
        opt_shape,
        encode_outcome::<Option<Opaque>>(RowOutcome::Ok(Some(Opaque(9)))),
    );
    assert_eq!(outcome.status, ProviderResultStatus::Ok as u8);
    assert_eq!(outcome.refs, vec![9]);
    assert_eq!(outcome.payload, vec![1]);

    let tuple_shape = Shape::tuple(&[
        Shape::elem(TY_OPAQUE),
        Shape::elem(TY_STRING),
        Shape::elem(TY_BYTES),
    ]);
    let outcome = component_outcome_from_result(
        tuple_shape,
        encode_outcome::<(Opaque, RutStringHandle, RutBytesHandle)>(RowOutcome::Ok((
            Opaque(11),
            RutStringHandle::from("hi"),
            RutBytesHandle::from([1u8, 2].as_slice()),
        ))),
    );
    assert_eq!(outcome.status, ProviderResultStatus::Ok as u8);
    assert_eq!(outcome.refs, vec![11]);
    let mut expected = Vec::new();
    expected.extend_from_slice(&3u32.to_le_bytes());
    expected.extend_from_slice(&2u32.to_le_bytes());
    expected.extend_from_slice(b"hi");
    expected.extend_from_slice(&2u32.to_le_bytes());
    expected.extend_from_slice(&[1, 2]);
    assert_eq!(outcome.payload, expected);

    // The normalized payload is no longer a raw provider payload (opaque
    // bytes are omitted and carried in `refs`).
    let ty = parse_shape(&tuple_shape).unwrap();
    assert!(rut_provider::codec::decode_ty(&ty, &mut Cursor::new(&outcome.payload)).is_err());
}

#[test]
fn component_outcome_failed_and_cancelled_pass_through() {
    let trap = Trap::new(TrapKind::Panic, "boom");
    let outcome = component_outcome_from_result(
        Shape::elem(TY_INT32),
        encode_outcome::<i32>(RowOutcome::Failed(trap)),
    );
    assert_eq!(outcome.status, ProviderResultStatus::Failed as u8);
    assert!(outcome.refs.is_empty());
    let packet = TrapPacket::decode(&outcome.payload).expect("trap packet");
    assert_eq!(packet.kind(), TrapKind::Panic);
    assert_eq!(packet.message(), b"boom");

    let outcome = component_outcome_from_result(
        Shape::elem(TY_INT32),
        encode_outcome::<i32>(RowOutcome::Cancelled),
    );
    assert_eq!(outcome.status, ProviderResultStatus::Cancelled as u8);
    assert!(outcome.refs.is_empty());
    assert!(outcome.payload.is_empty());

    // A payload whose bytes do not match the declared shape maps to a FAILED
    // ProviderProtocol trap instead of leaving an undecodable OK outcome.
    let bad = encode_outcome::<RutStringHandle>(RowOutcome::Ok(RutStringHandle::from("x")));
    let outcome = component_outcome_from_result(Shape::elem(TY_INT32), bad);
    assert_eq!(outcome.status, ProviderResultStatus::Failed as u8);
    let packet = TrapPacket::decode(&outcome.payload).expect("protocol trap packet");
    assert_eq!(packet.kind(), TrapKind::ProviderProtocol);
}

#[test]
fn wire_codec_shapes_match_component_outcome_fields() {
    assert_eq!(<Opaque as Wire>::shape(), Shape::elem(TY_OPAQUE));
    assert_eq!(<i32 as Wire>::shape(), Shape::elem(TY_INT32));
    let bytes = 7u32.to_le_bytes();
    let mut c = Cursor::new(&bytes);
    assert_eq!(<Opaque as Wire>::decode(&mut c).unwrap(), Opaque(7));
    c.finish().unwrap();
}

#[test]
fn component_outcome_normalizes_array_and_map_opaque_refs_in_field_order() {
    let array_shape = Shape::array(Shape::elem(TY_OPAQUE));
    let outcome = component_outcome_from_result(
        array_shape,
        encode_outcome::<RutArrayHandle<Opaque>>(RowOutcome::Ok(RutArrayHandle::from_vec(vec![
            Opaque(3),
            Opaque(5),
        ]))),
    );
    assert_eq!(outcome.status, ProviderResultStatus::Ok as u8);
    assert_eq!(outcome.refs, vec![3, 5]);
    assert_eq!(outcome.payload, 2u32.to_le_bytes());

    let map_shape = Shape::map(Shape::elem(TY_STRING), Shape::elem(TY_OPAQUE));
    let map = RutMapHandle::from_entries(vec![
        (RutStringHandle::from("a"), Opaque(7)),
        (RutStringHandle::from("bb"), Opaque(9)),
    ]);
    let outcome = component_outcome_from_result(
        map_shape,
        encode_outcome::<RutMapHandle<RutStringHandle, Opaque>>(RowOutcome::Ok(map)),
    );
    assert_eq!(outcome.status, ProviderResultStatus::Ok as u8);
    assert_eq!(outcome.refs, vec![7, 9]);
    let mut expected = Vec::new();
    expected.extend_from_slice(&2u32.to_le_bytes());
    expected.extend_from_slice(&1u32.to_le_bytes());
    expected.extend_from_slice(b"a");
    expected.extend_from_slice(&2u32.to_le_bytes());
    expected.extend_from_slice(b"bb");
    assert_eq!(outcome.payload, expected);
}
