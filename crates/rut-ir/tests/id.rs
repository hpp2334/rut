use rut_ir::{TypeId, BOOT_SCOPE};

#[test]
fn boot_ids_pack_to_themselves() {
    for d in 0..16u32 {
        assert_eq!(TypeId::pack(BOOT_SCOPE, d).as_bits(), d);
        assert_eq!(TypeId::from_bits(d).scope_id(), BOOT_SCOPE);
        assert_eq!(TypeId::from_bits(d).local_id(), d);
    }
}

#[test]
fn round_trips_a_module_id() {
    let id = TypeId::pack(3, 4097);
    assert_eq!(id.scope_id(), 3);
    assert_eq!(id.local_id(), 4097);
    assert_eq!(TypeId::pack(id.scope_id(), id.local_id()), id);
}

#[test]
fn display_prints_the_bits() {
    assert_eq!(TypeId::from_bits(18).to_string(), "18");
    assert_eq!(TypeId::pack(BOOT_SCOPE, 15).to_string(), "15");
    let id = TypeId::pack(3, 4097);
    assert_eq!(id.to_string(), id.as_bits().to_string());
}
