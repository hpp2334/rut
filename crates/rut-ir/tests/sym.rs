use rut_ir::sym::*;
/// Every `sym::` constant must address its documented text — the
/// table and the constants may never drift apart.
#[test]
fn well_known_consts_match_the_table() {
    let cases: &[(&str, IdentId)] = &[
        ("self", SELF),
        ("Self", SELF_TY),
        ("nil", NIL),
        ("len", LEN),
        ("new", NEW),
        ("slice", SLICE),
        ("str", STR),
        ("bytes", BYTES),
        ("f32", F32),
        ("f64", F64),
        ("opaque", OPAQUE),
        ("Iterable", ITERABLE),
        ("downcast", DOWNCAST),
        ("panic", PANIC),
        ("join", JOIN),
        ("from", FROM),
        ("zeroed", ZEROED),
        ("from_code", FROM_CODE),
        ("code_at", CODE_AT),
        ("starts_with", STARTS_WITH),
        ("push", PUSH),
        ("Weak", WEAK),
        // the async vocabulary
        ("Future", FUTURE),
        ("RunContext", RUN_CONTEXT),
        ("yield", YIELD),
        ("__sleep", SLEEP_RAW),
        // the disposal surface
        ("Disposal", DISPOSAL),
        ("DisposalContext", DISPOSAL_CONTEXT),
        // the marker vocabulary + the cx name
        ("disposal", DISPOSAL_MARKER),
        ("cx", CX),
        // the erasure box's inverse
        ("unopaque", UNOPAQUE),
        // the bytes pair's fresh owned join
        ("concat", CONCAT),
        ("?str", OPT_STR),
        ("pop", POP),
        ("map", MAP),
        ("put", PUT),
        ("get", GET),
        ("has", HAS),
        ("remove", REMOVE),
        ("with_capacity", WITH_CAPACITY),
        // the type vocabulary's one spelling + the ungated question
        ("__builtin_typeof", BUILTIN_TYPEOF),
        ("is_same_type", IS_SAME_TYPE),
        // the structured-competition mints (the call-site arms key on
        // the well-known id)
        ("__select2", SELECT2_RAW),
        ("__select_all", SELECT_ALL_RAW),
        ("__completer", COMPLETER_RAW),
        // Phase 5 — structural family tags + the value-type row
        ("Value", VALUE),
        ("Tuple", TUPLE),
        ("[interface]", IFACE_OBJ),
        ("#frame", FRAME),
        ("#ckpt", CKPT),
        ("#cell", CELL),
        ("function", FN),
    ];
    for (text, id) in cases {
        let mut i = Interner::new();
        assert_eq!(i.lookup(text), Some(*id));
        assert_eq!(i.intern(text), *id, "intern must not re-assign");
    }
    // the table is the row source of truth: ids are wire vocabulary and
    // never move, while a row's Rust-side alias dies when no code reads
    // it — so every case above answers through the FORWARD door: the
    // well-known text looks up (and interns) to its pinned id on a
    // fresh interner, the prefix boundary the whole session shares.
    let i = Interner::new();
    for (text, id) in cases {
        assert_eq!(i.lookup(text), Some(*id), "table and cases disagree");
    }
}

#[test]
fn interning_is_content_addressed_and_append_only() {
    let mut i = Interner::new();
    let a = i.intern("Point");
    let b = i.intern("Point");
    let c = i.intern("other");
    assert_eq!(a, b);
    assert_ne!(a, c);
    // user names start after the table: the first instance-local id
    // sits above every well-known const's row (the forward door answers
    // its own id, never a table entry)
    assert_eq!(i.lookup("Point"), Some(a));
    assert_eq!(i.intern("Point"), a);
    assert!(a > COMPLETER_RAW, "user names start after the table");
}

#[test]
fn every_interner_agrees_on_well_known_ids() {
    let mut i = Interner::new();
    // user names interned on top do not move the well-known range
    let point = i.intern("Point");
    assert_eq!(i.lookup("self"), Some(SELF));
    assert_eq!(i.lookup("Point"), Some(point));
    assert_eq!(i.intern("Self"), SELF_TY);
}
