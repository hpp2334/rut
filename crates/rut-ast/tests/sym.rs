use rut_ast::sym::*;
/// Every `sym::` constant must address its documented text — the
/// table and the constants may never drift apart.
#[test]
fn well_known_consts_match_the_table() {
    let cases: &[(&str, IdentId)] = &[
        ("self", SELF),
        ("Self", SELF_TY),
        ("nil", NIL),
        ("length", LEN),
        ("new", NEW),
        ("slice", SLICE),
        ("boolean", BOOL),
        ("string", STR),
        ("bytes", BYTES),
        ("float32", F32),
        ("float64", F64),
        ("int8", I8),
        ("int16", I16),
        ("int32", I32),
        ("int64", I64),
        ("uint8", U8),
        ("uint16", U16),
        ("uint32", U32),
        ("uint64", U64),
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
        ("abort", ABORT),
        ("sleep", SLEEP),
        // the launcher rows' surface names (`builtin`'s private rows)
        ("launch", LAUNCH),
        ("race2", RACE2),
        ("race_all", RACE_ALL),
        ("completer", COMPLETER),
        ("resolve", RESOLVE),
        // the erasure box's inverse
        ("unopaque", UNOPAQUE),
        // the bytes pair's fresh owned join
        ("concat", CONCAT),
        ("?string", OPT_STR),
        ("?bytes", OPT_BYTES),
        ("?opaque", OPT_OPAQUE),
        ("?uint8", OPT_U8),
        ("?uint16", OPT_U16),
        ("?uint32", OPT_U32),
        ("?uint64", OPT_U64),
        ("?int8", OPT_I8),
        ("?int16", OPT_I16),
        ("?int32", OPT_I32),
        ("?int64", OPT_I64),
        ("?float32", OPT_F32),
        ("?float64", OPT_F64),
        ("?boolean", OPT_BOOL),
        ("column", COL),
        ("StackTrace", STACK_TRACE),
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
        // Phase 5 — structural family tags + the value-type row
        ("Value", VALUE),
        ("Tuple", TUPLE),
        ("[interface]", IFACE_OBJ),
        ("#cell", CELL),
        ("function", FN),
    ];
    for (text, id) in cases {
        let mut i = Interner::new();
        assert_eq!(i.lookup(text), Some(*id));
        assert_eq!(i.intern(text), *id, "intern must not re-assign");
    }
    // the table is the row source of truth: it is dense and a row's
    // position is its id — when a convention dies its row is deleted and
    // the survivors renumber, so every case above answers through the
    // FORWARD door: the well-known text looks up (and interns) to its
    // pinned id on a fresh interner, the prefix boundary the whole
    // session shares.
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
    assert!(a > RESOLVE, "user names start after the table");
}

#[test]
fn the_retired_abbreviations_are_not_well_known() {
    let i = Interner::new();
    for old in [
        "len", "col", "str", "bool", "i8", "i16", "i32", "i64", "u8", "u16", "u32", "u64", "f32",
        "f64", "?str", "?bool", "?u8", "?i8", "?f32",
    ] {
        assert_eq!(i.lookup(old), None, "`{old}` must not be a well-known row");
    }
    assert_eq!(i.lookup("length"), Some(LEN));
    assert_eq!(i.lookup("column"), Some(COL));
    assert_eq!(i.lookup("string"), Some(STR));
    assert_eq!(i.lookup("boolean"), Some(BOOL));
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
