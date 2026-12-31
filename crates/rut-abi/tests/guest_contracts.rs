use rut_abi::layout::*;
use rut_abi::static_data::*;

#[test]
fn layout_regions_do_not_overlap_and_page_formulas_hold() {
    for w in REGIONS.windows(2) {
        let (n1, b1, l1) = w[0];
        let (n2, b2, _) = w[1];
        assert_eq!(b1 + l1, b2, "{n1} does not abut {n2}");
    }
    let (_, last_b, last_l) = REGIONS[REGIONS.len() - 1];
    assert_eq!(last_b + last_l, TRAP_SLOT_END);
    assert_eq!(TRAP_SLOT_END, 0xD4010);
    const { assert!(TRAP_SLOT_END < STATIC_BASE) };
    assert_eq!(RUNTIME_STACK_TOP, 0x80000);
    assert_eq!(RUNTIME_DATA_BASE, 0x80000);
    assert_eq!(RUNTIME_DATA_END, 0xC0000);
    assert_eq!(SHADOW_STACK_BYTES, 0x4000);
    assert_eq!(TRAP_SCRATCH_END, 0xD4000);
    assert_eq!(TRAP_SLOT_BASE, 0xD4000);
    assert_eq!(TRAP_SLOT_LEN_OFFSET, 0);
    assert_eq!(TRAP_SLOT_SCRATCH_OFFSET, 4);
    assert_eq!(TRAP_SLOT_SHADOW_DEPTH_OFFSET, 8);
    assert_eq!(TRAP_SLOT_SHADOW_OVERFLOW_OFFSET, 12);
    assert_eq!(STATIC_BASE, 0x400000);
    assert_eq!(align_up(0, 16), 0);
    assert_eq!(align_up(1, 16), 16);
    assert_eq!(align_up(16, 16), 16);
    assert_eq!(heap_start(STATIC_BASE + 1), STATIC_BASE + 16);
    let hs = STATIC_BASE;
    assert_eq!(
        initial_pages(hs),
        (hs as u64 + INITIAL_HEAP_BYTES).div_ceil(PAGE_SIZE as u64) as u32
    );
    assert_eq!(max_pages(hs, None), MAX_MEMORY_PAGES);
    assert_eq!(max_pages(hs, Some(0)), initial_pages(hs));
    assert_eq!(max_pages(hs, Some(u64::MAX)), MAX_MEMORY_PAGES);
    assert_eq!(
        max_pages(hs, Some(64 * 1024 * 1024)),
        ((hs as u64 + 64 * 1024 * 1024).div_ceil(PAGE_SIZE as u64) as u32)
    );
    assert_eq!(clamp_heap_limit_i64(u64::MAX), i64::MAX);
    assert_eq!(clamp_heap_limit_i64(1 << 20), 1 << 20);
}

#[test]
fn static_data_header_and_cell_constants() {
    assert_eq!(CELL_HEADER_BYTES, 32);
    assert_eq!(CELL_MAGIC, 0x4345_4c4c);
    assert_eq!(STATIC_DATA_HEADER_BYTES, 96);
    assert_eq!(TYPE_DESC_BYTES, 60);
    assert_eq!(FIELD_DESC_BYTES, 16);
    assert_eq!(MEMBER_DESC_BYTES, 16);
    assert_eq!(VTABLE_DESC_BYTES, 16);
    assert_eq!(VTABLE_ENTRY_BYTES, 16);
    assert_eq!(header_offset::VTABLE_ENTRY_COUNT, 84);
    assert_eq!(header_offset::VTABLE_ENTRIES_OFF, 88);
    assert_eq!(TRACE_FN_DESC_BYTES, 24);
    assert_eq!(trace_fn_offset::MODULE_OFF, 16);
    assert_eq!(trace_fn_offset::MODULE_LEN, 20);
    assert_eq!(TRACE_SITE_DESC_BYTES, 16);
    assert_eq!(trace_site_offset::LINE, 0);
    assert_eq!(trace_site_offset::COL, 4);
    assert_eq!(trace_site_offset::FN_ID, 8);
    assert_eq!(trace_site_offset::CALL_SITE, 12);
    assert_eq!(CellKind::from_u32(8), Some(CellKind::Future));
    assert_eq!(TypeKind::from_u32(18), Some(TypeKind::Struct));
    assert!(TypeKind::Str.is_ref());
    assert!(!TypeKind::I32.is_ref());
}
