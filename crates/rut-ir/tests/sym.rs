use rut_ir::sym::*;

/// Every `sym::` constant must address its documented text — the
/// table and the constants may never drift apart.
#[test]
fn well_known_consts_match_the_table() {
    let cases: &[(&str, IdentId)] = &[
        ("self", SELF),
        ("Self", SELF_TY),
        ("nil", NIL),
        ("iterate", ITERATE),
        ("len", LEN),
        ("set", SET),
        ("new", NEW),
        ("code", CODE),
        ("encode", ENCODE),
        ("decode", DECODE),
        ("slice", SLICE),
        ("bool", BOOL),
        ("str", STR),
        ("bytes", BYTES),
        ("f32", F32),
        ("f64", F64),
        ("i8", I8),
        ("i16", I16),
        ("i32", I32),
        ("i64", I64),
        ("u8", U8),
        ("u16", U16),
        ("u32", U32),
        ("u64", U64),
        ("Array", ARRAY),
        ("opaque", OPAQUE),
        ("Iterable", ITERABLE),
        ("downcast", DOWNCAST),
        ("panic", PANIC),
        ("make_ptr", MAKE_PTR),
        ("join", JOIN),
        ("from", FROM),
        ("zeroed", ZEROED),
        ("from_code", FROM_CODE),
        ("wrapping_add", WRAPPING_ADD),
        ("wrapping_sub", WRAPPING_SUB),
        ("wrapping_mul", WRAPPING_MUL),
        ("wrapping_shl", WRAPPING_SHL),
        ("saturating_add", SATURATING_ADD),
        ("saturating_sub", SATURATING_SUB),
        ("saturating_mul", SATURATING_MUL),
        ("checked_add", CHECKED_ADD),
        ("checked_sub", CHECKED_SUB),
        ("checked_mul", CHECKED_MUL),
        ("NAN", NAN),
        ("clone", CLONE),
        ("capture_stacktrace", CAPTURE_STACKTRACE),
        ("StackTrace", STACK_TRACE),
        ("name", NAME),
        ("line", LINE),
        ("col", COL),
        ("render", RENDER),
        ("Opt", OPT),
        ("code_at", CODE_AT),
        ("scan", SCAN),
        ("starts_with", STARTS_WITH),
        ("push", PUSH),
        ("push_code", PUSH_CODE),
        ("finish", FINISH),
        ("Weak", WEAK),
        ("upgrade", UPGRADE),
        // the async vocabulary
        ("Future", FUTURE),
        ("RunContext", RUN_CONTEXT),
        ("yield", YIELD),
        ("checkpoint", CHECKPOINT),
        ("next_checkpoint", NEXT_CHECKPOINT),
        ("cancelled", CANCELLED),
        ("abort", ABORT),
        ("sleep", SLEEP),
        ("launch_future", LAUNCH_FUTURE),
        ("LaunchedFutureHandle", LAUNCHED_FUTURE_HANDLE),
        ("__launch", LAUNCH_RAW),
        ("__abort", ABORT_RAW),
        ("__sleep", SLEEP_RAW),
        ("__sleep_yield", SLEEP_YIELD),
        // the disposal surface
        ("Disposal", DISPOSAL),
        ("DisposalContext", DISPOSAL_CONTEXT),
        // the marker vocabulary + the injected cx binding
        ("disposal", DISPOSAL_MARKER),
        ("cx", CX),
        // the erasure box's inverse
        ("unopaque", UNOPAQUE),
        // the poison type's row name
        ("<err>", ERR),
        // the bytes pair's fresh owned join
        ("concat", CONCAT),
        // the codec family
        ("encode_utf8", ENCODE_UTF8),
        ("decode_utf8", DECODE_UTF8),
        ("decode_utf8_lossy", DECODE_UTF8_LOSSY),
        ("?str", OPT_STR),
        ("?bytes", OPT_BYTES),
        ("?opaque", OPT_OPAQUE),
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
        // the float math surface
        ("sqrt", SQRT),
        ("floor", FLOOR),
        ("ceil", CEIL),
        ("round", ROUND),
        ("trunc", TRUNC),
        ("exp", EXP),
        ("ln", LN),
        ("log2", LOG2),
        ("log10", LOG10),
        ("sin", SIN),
        ("cos", COS),
        ("tan", TAN),
        ("asin", ASIN),
        ("acos", ACOS),
        ("atan", ATAN),
        ("sinh", SINH),
        ("cosh", COSH),
        ("tanh", TANH),
        ("pow", POW),
        ("atan2", ATAN2),
        ("hypot", HYPOT),
        ("copysign", COPYSIGN),
        ("fma", FMA),
        ("abs", ABS),
        ("min", MIN),
        ("max", MAX),
        ("signum", SIGNUM),
    ];
    for (text, id) in cases {
        assert_eq!(WELL_KNOWN.get(id.0 as usize), Some(text), "id {id:?}");
        let mut i = Interner::new();
        assert_eq!(i.name(*id), *text);
        assert_eq!(i.lookup(text), Some(*id));
        assert_eq!(i.intern(text), *id, "intern must not re-assign");
    }
    // the table is dense: every row carries its const
    assert_eq!(WELL_KNOWN.len(), cases.len(), "table and cases disagree");
}

#[test]
fn interning_is_content_addressed_and_append_only() {
    let mut i = Interner::new();
    let a = i.intern("Point");
    let b = i.intern("Point");
    let c = i.intern("other");
    assert_eq!(a, b);
    assert_ne!(a, c);
    assert!(
        a.0 >= i.well_known_len(),
        "user names start after the table"
    );
    assert_eq!(i.name(a), "Point");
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

#[test]
fn tail_round_trips() {
    let mut i = Interner::new();
    i.intern("Point");
    i.intern("Vec");
    let tail: Vec<Box<str>> = i.names()[i.well_known_len() as usize..].to_vec();
    let mut j = Interner::new();
    j.extend_tail(tail);
    assert_eq!(j.lookup("Point"), i.lookup("Point"));
    assert_eq!(j.lookup("Vec"), i.lookup("Vec"));
    assert_eq!(j.well_known_len(), j.names().len() as u32 - 2);
}
