use rut_ir::TypeId;

/// The id is a row's index: `from_bits`/`as_bits` round-trip, and the
/// boot ids are the table's first rows (nil is row 0).
#[test]
fn from_bits_and_as_bits_round_trip() {
    for bits in [0u32, 1, 8, 15, 30, 4097] {
        let id = TypeId::from_bits(bits);
        assert_eq!(id.as_bits(), bits);
        assert_eq!(TypeId::from_bits(id.as_bits()), id);
    }
}

#[test]
fn display_prints_the_bits() {
    assert_eq!(TypeId::from_bits(18).to_string(), "18");
    assert_eq!(TypeId::from_bits(15).to_string(), "15");
    let id = TypeId::from_bits(4097);
    assert_eq!(id.to_string(), id.as_bits().to_string());
}
