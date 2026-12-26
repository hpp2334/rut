use super::IdentId;

/// The well-known table — dense; a row's position IS its id (every
/// compiled module and every `sym::` constant below bakes the ids).
/// Stability is the id-table law: rows whose conventions died are
/// deleted and the survivors renumber.
pub(crate) const WELL_KNOWN: &[&str] = &[
    "self",               // SELF
    "Self",               // SELF_TY
    "nil",                // NIL
    "iterate",            // ITERATE
    "len",                // LEN
    "set",                // SET
    "new",                // NEW
    "code",               // CODE
    "encode",             // ENCODE
    "decode",             // DECODE
    "slice",              // SLICE
    "bool",               // BOOL
    "str",                // STR
    "bytes",              // BYTES
    "f32",                // F32
    "f64",                // F64
    "i8",                 // I8
    "i16",                // I16
    "i32",                // I32
    "i64",                // I64
    "u8",                 // U8
    "u16",                // U16
    "u32",                // U32
    "u64",                // U64
    "Array",              // ARRAY
    "opaque",             // OPAQUE
    "Iterable",           // ITERABLE
    "downcast",           // DOWNCAST
    "panic",              // PANIC
    "make_ptr",           // MAKE_PTR
    "join",               // JOIN
    "from",               // FROM
    "zeroed",             // ZEROED
    "from_code",          // FROM_CODE
    "wrapping_add",       // WRAPPING_ADD
    "wrapping_sub",       // WRAPPING_SUB
    "wrapping_mul",       // WRAPPING_MUL
    "wrapping_shl",       // WRAPPING_SHL
    "saturating_add",     // SATURATING_ADD
    "saturating_sub",     // SATURATING_SUB
    "saturating_mul",     // SATURATING_MUL
    "checked_add",        // CHECKED_ADD
    "checked_sub",        // CHECKED_SUB
    "checked_mul",        // CHECKED_MUL
    "NAN",                // NAN
    "clone",              // CLONE
    "capture_stacktrace", // CAPTURE_STACKTRACE
    "StackTrace",         // STACK_TRACE
    "name",               // NAME
    "line",               // LINE
    "col",                // COL
    "render",             // RENDER
    "Opt",                // OPT
    "code_at",            // CODE_AT
    "scan",               // SCAN
    "starts_with",        // STARTS_WITH
    "push",               // PUSH
    "push_code",          // PUSH_CODE
    "finish",             // FINISH
    "Weak",               // WEAK
    "upgrade",            // UPGRADE
    // the async vocabulary: the surface names the parked-stack
    // lane shares (the `Future<T>` spelling, the receipts). The
    // launcher rows' ids (`launch`/`abort`/`sleep`/`race2`/
    // `race_all`/`completer`/`resolve`) ride the tail.
    "Future",               // FUTURE
    "RunContext",           // RUN_CONTEXT
    "checkpoint",           // CHECKPOINT
    "next_checkpoint",      // NEXT_CHECKPOINT
    "cancelled",            // CANCELLED
    "abort",                // ABORT
    "sleep",                // SLEEP
    "launch_future",        // LAUNCH_FUTURE
    "LaunchedFutureHandle", // LAUNCHED_FUTURE_HANDLE
    // the disposal surface (the cell-death contract): the Disposal
    // trait and the context type its one member takes. Well-known so
    // every interner agrees on the surface names.
    "Disposal",        // DISPOSAL
    "DisposalContext", // DISPOSAL_CONTEXT
    // v20 — the marker vocabulary + the cx name: the bracket
    // marker's contextual word (v31 retired `[iterable]`/`[constructor]`
    // — the row entries left with them, survivors renumbered dense).
    // `cx` itself is an ordinary free name — the wire vocabulary stays
    // append-only, so the const survives its reader.
    "disposal", // DISPOSAL_MARKER
    "cx",       // CX
    // the erasure box's inverse: `unopaque<T>(b) -> T` — the typed
    // recovery whose mismatch is the bad-cast trap (downcast is the
    // checked `?T` recovery).
    "unopaque", // UNOPAQUE
    // the poison type's row name (the tykind-err lane): the boot row's
    // label for a type annotation that failed to resolve. Never a
    // surface word — no source spelling resolves to it, user code
    // cannot name it; the checker mints the id directly (the next
    // lane's swap). Appended at the END: interner ids are wire
    // vocabulary — append-only, never renumbered.
    "<err>", // ERR
    // the bytes pair's fresh owned join: `bytes.concat(a, b)` — the
    // second materializing op beside `clone`. Appended at the END
    // (interner ids are wire vocabulary — append-only, never
    // renumbered).
    "concat", // CONCAT
    // the codec family: the str↔bytes conversions as free fns — the
    // `str.encode`/`bytes.decode` members' named, import-gated
    // replacements (the ambient-vocabulary law: `prelude` is
    // vocabulary, gated `pub` is action; a conversion a program CALLS
    // resolves through `use builtin::{ .. }`). Appended at the END
    // (interner ids are wire vocabulary — append-only, never
    // renumbered).
    "encode_utf8",       // ENCODE_UTF8
    "decode_utf8",       // DECODE_UTF8
    "decode_utf8_lossy", // DECODE_UTF8_LOSSY
    // the boot optionals' row names (the `?` is the spelling)
    "?str",    // OPT_STR
    "?bytes",  // OPT_BYTES
    "?opaque", // OPT_OPAQUE
    // the one-sequence law's removal member: `a.pop()` on the growable
    // `[T]`. Appended at the END (interner ids are wire vocabulary —
    // append-only, never renumbered).
    "pop", // POP
    // the keyed primitive's head — `map<K, V>` is the language's boot
    // vocabulary, never a package name
    "map", // MAP
    // the keyed primitive's member surface — appended at the END
    // (interner ids are wire vocabulary — append-only, never renumbered)
    "put",           // PUT
    "get",           // GET
    "has",           // HAS
    "remove",        // REMOVE
    "with_capacity", // WITH_CAPACITY
    // (v37 — the `typeid`/`typeof` spellings died with the vocabulary
    // amendment v3: the raw id word is `__builtin_typeof` now, the
    // type-position `typeof` lane is gone; the rows left the table,
    // the survivors renumbered dense — the v32 deletion precedent.)
    // the float math surface — the `primitive f32`/`f64` bodies' 27
    // member names (the members the engine lowers to the per-width
    // `Nat` rows; `float_member` is the table). Well-known so every
    // interner agrees on the method-table keys, like the integers'
    // numeric-method block above. Appended at the END (interner ids
    // are wire vocabulary — append-only, never renumbered).
    "sqrt",     // SQRT
    "floor",    // FLOOR
    "ceil",     // CEIL
    "round",    // ROUND
    "trunc",    // TRUNC
    "exp",      // EXP
    "ln",       // LN
    "log2",     // LOG2
    "log10",    // LOG10
    "sin",      // SIN
    "cos",      // COS
    "tan",      // TAN
    "asin",     // ASIN
    "acos",     // ACOS
    "atan",     // ATAN
    "sinh",     // SINH
    "cosh",     // COSH
    "tanh",     // TANH
    "pow",      // POW
    "atan2",    // ATAN2
    "hypot",    // HYPOT
    "copysign", // COPYSIGN
    "fma",      // FMA
    "abs",      // ABS
    "min",      // MIN
    "max",      // MAX
    "signum",   // SIGNUM
    // the type vocabulary's one spelling (v37 — `typeid` renamed): the
    // raw type-id word, a grammar keyword spellable only inside
    // core/core_host (the `__builtin_*` namespace law). Appended at the
    // END (interner ids are wire vocabulary — append-only, never
    // renumbered).
    "__builtin_typeof", // BUILTIN_TYPEOF
    // the static type question's ungated fn — `core::ty::is_same_type<T,
    // U>()` (the lir call-site fold keys on the well-known row + the
    // core-pkg origin). Appended at the END.
    "is_same_type", // IS_SAME_TYPE
    // Phase 5 — the structural family tags + the value-type row: rows
    // named by family id, never by a synthesized spelling (append-only:
    // ids are wire vocabulary, never renumbered).
    "Value",       // VALUE
    "Tuple",       // TUPLE
    "[interface]", // IFACE_OBJ
    "#cell",       // CELL
    "function",    // FN
    "capture",     // CAPTURE
    "to_int",      // TO_INT
    // the crossing optionals' row names (the one-lane-table law): the
    // boot `?T` lane of every crossing elem, the `?` part of the
    // spelling like the three answer rows above. Appended at the END
    // (interner ids are wire vocabulary — append-only, never
    // renumbered).
    "?u8",   // OPT_U8
    "?u16",  // OPT_U16
    "?u32",  // OPT_U32
    "?u64",  // OPT_U64
    "?i8",   // OPT_I8
    "?i16",  // OPT_I16
    "?i32",  // OPT_I32
    "?i64",  // OPT_I64
    "?f32",  // OPT_F32
    "?f64",  // OPT_F64
    "?bool", // OPT_BOOL
    // the launcher's surface names (the parked-stack law): the seven
    // capability-gated intrinsic rows `builtin::launcher` declares and
    // `futures` lowers through — the engine's own async vocabulary
    // (`launch`, `abort`, `sleep`, `race2`, `race_all`, `completer`,
    // `resolve`; `abort` and `sleep` ride the rows above). Appended at
    // the END (interner ids are wire vocabulary — append-only, never
    // renumbered).
    "launch",    // LAUNCH
    "race2",     // RACE2
    "race_all",  // RACE_ALL
    "completer", // COMPLETER
    "resolve",   // RESOLVE
];

/// The well-known symbols — ids into `WELL_KNOWN`, meaningful in every
/// interner instance. Table and constants move together: when a row's
/// convention dies the row is deleted and the survivors renumber, so
/// every id below names a live row.
///
/// Used as `rut_ir::SELF` etc.
pub const SELF: IdentId = IdentId(0); // `self`
pub const SELF_TY: IdentId = IdentId(1); // `Self`
pub const NIL: IdentId = IdentId(2);
pub const LEN: IdentId = IdentId(4);
pub const NEW: IdentId = IdentId(6);
pub const SLICE: IdentId = IdentId(10);
pub(crate) const BOOL: IdentId = IdentId(11);
pub const STR: IdentId = IdentId(12);
pub const BYTES: IdentId = IdentId(13);
pub const F32: IdentId = IdentId(14);
pub const F64: IdentId = IdentId(15);
pub(crate) const I8: IdentId = IdentId(16);
pub(crate) const I16: IdentId = IdentId(17);
pub(crate) const I32: IdentId = IdentId(18);
pub(crate) const I64: IdentId = IdentId(19);
pub(crate) const U8: IdentId = IdentId(20);
pub(crate) const U16: IdentId = IdentId(21);
pub(crate) const U32: IdentId = IdentId(22);
pub(crate) const U64: IdentId = IdentId(23);
pub const OPAQUE: IdentId = IdentId(25);
/// The iteration contract's name — a type is iterable when it registers
/// `impl Iterable<E> for T` (the old `Iterator` spelling retired).
pub const ITERABLE: IdentId = IdentId(26);
pub const DOWNCAST: IdentId = IdentId(27);
pub const PANIC: IdentId = IdentId(28);
pub const JOIN: IdentId = IdentId(30);
pub const FROM: IdentId = IdentId(31);
pub const ZEROED: IdentId = IdentId(32);
pub const FROM_CODE: IdentId = IdentId(33);
// builtin's numeric-method names (the integer prims' `primitive` bodies) + `NAN`, builtin's first const — well-known so every interner
// agrees on the method-table keys
pub(crate) const WRAPPING_ADD: IdentId = IdentId(34);
pub(crate) const WRAPPING_SUB: IdentId = IdentId(35);
pub(crate) const WRAPPING_MUL: IdentId = IdentId(36);
pub(crate) const WRAPPING_SHL: IdentId = IdentId(37);
pub(crate) const SATURATING_ADD: IdentId = IdentId(38);
pub(crate) const SATURATING_SUB: IdentId = IdentId(39);
pub(crate) const SATURATING_MUL: IdentId = IdentId(40);
pub(crate) const CHECKED_ADD: IdentId = IdentId(41);
pub(crate) const CHECKED_SUB: IdentId = IdentId(42);
pub(crate) const CHECKED_MUL: IdentId = IdentId(43);
// the json-perf batch phase 2's general scan/classify surface: the `str`
// members `code_at`/`scan`/`starts_with` — well-known so every interner
// agrees on the surface names (the tokenizer primitives ANY parser
// wants; the engine never learns json)
pub const CODE_AT: IdentId = IdentId(53);
pub const STARTS_WITH: IdentId = IdentId(55);
pub const PUSH: IdentId = IdentId(56);

// the weak-reference surface: the `Weak<T>` struct
// and its one member `upgrade()` (`docs/src/reference/weak-refs.md`)
pub const WEAK: IdentId = IdentId(59);

// the async vocabulary (the parked-stack law's surface)
pub const FUTURE: IdentId = IdentId(61);
pub const RUN_CONTEXT: IdentId = IdentId(62);
pub const LAUNCHED_FUTURE_HANDLE: IdentId = IdentId(69);
// the launcher rows' surface names: `abort` and `sleep` ride the
// vocabulary rows above; the five the capability module adds ride the
// tail (the table is dense — a row's position IS its id)
pub const ABORT: IdentId = IdentId(66);
pub const SLEEP: IdentId = IdentId(67);

// the disposal surface (the cell-death contract): the engine calls
// `dispose` when a value of an implementing type reaches refcount zero,
// minting one `DisposalContext` per call — well-known so every interner
// agrees on the surface names
pub const DISPOSAL: IdentId = IdentId(70);
pub const DISPOSAL_CONTEXT: IdentId = IdentId(71);
// v20 — the marker vocabulary + the cx name (v31 retired the
// `[iterable]`/`[constructor]` rows; the survivors renumbered dense)
pub const DISPOSAL_MARKER: IdentId = IdentId(72);
pub const CX: IdentId = IdentId(73);
// the erasure box's inverse
pub const UNOPAQUE: IdentId = IdentId(74);
// the poison type's row name (the boot row's label — never a surface
// spelling; see the WELL_KNOWN tail)
pub const ERR: IdentId = IdentId(75);
// the bytes pair's fresh owned join — `bytes.concat(a, b)` (appended:
// ids are wire vocabulary)
pub const CONCAT: IdentId = IdentId(76);
// The boot optionals' own row names — the `?` is part of the spelling
// (`?T` is a distinct type spelling, and the engine's string lookups
// derive frame/struct names from `type_name`, so the row must carry it).
pub const OPT_STR: IdentId = IdentId(80);
pub(crate) const OPT_BYTES: IdentId = IdentId(81);
pub(crate) const OPT_OPAQUE: IdentId = IdentId(82);
// (v37 — the `typeid`/`typeof` spellings died with the vocabulary
// amendment v3; the rows left the table, the survivors renumbered
// dense.)
// the float math surface — the `primitive f32`/`f64` bodies' member
// names (the float members' one lowering table is
// `crate::primitives::float_member`); appended: ids are wire vocabulary
pub(crate) const SQRT: IdentId = IdentId(90);
pub(crate) const FLOOR: IdentId = IdentId(91);
pub(crate) const CEIL: IdentId = IdentId(92);
pub(crate) const ROUND: IdentId = IdentId(93);
pub(crate) const TRUNC: IdentId = IdentId(94);
pub(crate) const EXP: IdentId = IdentId(95);
pub(crate) const LN: IdentId = IdentId(96);
pub(crate) const LOG2: IdentId = IdentId(97);
pub(crate) const LOG10: IdentId = IdentId(98);
pub(crate) const SIN: IdentId = IdentId(99);
pub(crate) const COS: IdentId = IdentId(100);
pub(crate) const TAN: IdentId = IdentId(101);
pub(crate) const ASIN: IdentId = IdentId(102);
pub(crate) const ACOS: IdentId = IdentId(103);
pub(crate) const ATAN: IdentId = IdentId(104);
pub(crate) const SINH: IdentId = IdentId(105);
pub(crate) const COSH: IdentId = IdentId(106);
pub(crate) const TANH: IdentId = IdentId(107);
pub(crate) const POW: IdentId = IdentId(108);
pub(crate) const ATAN2: IdentId = IdentId(109);
pub(crate) const HYPOT: IdentId = IdentId(110);
pub(crate) const COPYSIGN: IdentId = IdentId(111);
pub(crate) const FMA: IdentId = IdentId(112);
pub(crate) const ABS: IdentId = IdentId(113);
pub(crate) const MIN: IdentId = IdentId(114);
pub(crate) const MAX: IdentId = IdentId(115);
pub(crate) const SIGNUM: IdentId = IdentId(116);
// the type vocabulary's one spelling (v37 — `typeid` renamed): the
// raw type-id word, spellable only inside core/core_host (the
// `__builtin_*` namespace law); appended: ids are wire vocabulary
pub const BUILTIN_TYPEOF: IdentId = IdentId(117);
// the static type question's ungated fn (`core::ty::is_same_type`);
// appended: ids are wire vocabulary
pub const IS_SAME_TYPE: IdentId = IdentId(118);
// the one-sequence law's removal member (`a.pop()`); appended: ids are
// wire vocabulary
pub const POP: IdentId = IdentId(83);
// the keyed primitive's head — appended at the END (interner ids are
// wire vocabulary)
pub const MAP: IdentId = IdentId(84);
// the keyed primitive's member surface (appended: ids are wire
// vocabulary)
pub const PUT: IdentId = IdentId(85);
pub const GET: IdentId = IdentId(86);
pub const HAS: IdentId = IdentId(87);
pub const REMOVE: IdentId = IdentId(88);
pub const WITH_CAPACITY: IdentId = IdentId(89);
// Phase 5 — the structural family tags + the value-type row.
pub const VALUE: IdentId = IdentId(119);
pub const TUPLE: IdentId = IdentId(120);
pub const IFACE_OBJ: IdentId = IdentId(121);
pub const CELL: IdentId = IdentId(122);
pub const FN: IdentId = IdentId(123);
// appended: the intrinsic table spellings + the legacy enum helper name
pub const CAPTURE: IdentId = IdentId(124);
pub const TO_INT: IdentId = IdentId(125);
// the crossing optionals' row names (the one-lane-table law): the boot
// `?T` lane of every crossing elem — appended at the END (ids are wire
// vocabulary)
pub(crate) const OPT_U8: IdentId = IdentId(126);
pub(crate) const OPT_U16: IdentId = IdentId(127);
pub(crate) const OPT_U32: IdentId = IdentId(128);
pub(crate) const OPT_U64: IdentId = IdentId(129);
pub(crate) const OPT_I8: IdentId = IdentId(130);
pub(crate) const OPT_I16: IdentId = IdentId(131);
pub(crate) const OPT_I32: IdentId = IdentId(132);
pub(crate) const OPT_I64: IdentId = IdentId(133);
pub(crate) const OPT_F32: IdentId = IdentId(134);
pub(crate) const OPT_F64: IdentId = IdentId(135);
pub(crate) const OPT_BOOL: IdentId = IdentId(136);
// the launcher's surface names (the seven capability-gated intrinsic
// rows `builtin::launcher` declares); appended: ids are wire vocabulary
pub const LAUNCH: IdentId = IdentId(137);
pub const RACE2: IdentId = IdentId(138);
pub const RACE_ALL: IdentId = IdentId(139);
pub const COMPLETER: IdentId = IdentId(140);
pub const RESOLVE: IdentId = IdentId(141);
// existing rows surfaced as symbolic ids for the intrinsic table / VM
pub const STACK_TRACE: IdentId = IdentId(47);
pub const NAME: IdentId = IdentId(48);
pub const LINE: IdentId = IdentId(49);
pub const COL: IdentId = IdentId(50);
pub const RENDER: IdentId = IdentId(51);
pub const UPGRADE: IdentId = IdentId(60);
pub const ENCODE_UTF8: IdentId = IdentId(77);
pub const DECODE_UTF8: IdentId = IdentId(78);
pub const DECODE_UTF8_LOSSY: IdentId = IdentId(79);
// the structural family tags already in the table (Phase 5 uses their
// well-known ids as the family identity for array/opt rows).
pub const ARRAY: IdentId = IdentId(24);
pub const OPT: IdentId = IdentId(52);

/// The type a primitive name denotes (`sym::I32` -> `TY_I32`), or
/// `None` for non-type names. Mirrors the resolver's primitive table.
pub fn primitive_ty(id: IdentId) -> Option<crate::types::TypeId> {
    use crate::types::*;
    Some(match id {
        NIL => TY_NIL,
        BOOL => TY_BOOL,
        STR => TY_STR,
        BYTES => TY_BYTES,
        F32 => TY_F32,
        F64 => TY_F64,
        I8 => TY_I8,
        I16 => TY_I16,
        I32 => TY_I32,
        I64 => TY_I64,
        U8 => TY_U8,
        U16 => TY_U16,
        U32 => TY_U32,
        U64 => TY_U64,
        _ => return None,
    })
}

/// The primitive name a boot type id denotes (`TY_I32` -> `sym::I32`),
/// or `None` for a non-primitive row. The inverse of [`primitive_ty`],
/// plus `opaque` (the erasure box is a boot primitive with one member
/// but no `primitive_ty` row).
pub(crate) fn primitive_name(id: crate::types::TypeId) -> Option<IdentId> {
    use crate::types::*;
    Some(match id {
        TY_NIL => NIL,
        TY_BOOL => BOOL,
        TY_STR => STR,
        TY_BYTES => BYTES,
        TY_F32 => F32,
        TY_F64 => F64,
        TY_I8 => I8,
        TY_I16 => I16,
        TY_I32 => I32,
        TY_I64 => I64,
        TY_U8 => U8,
        TY_U16 => U16,
        TY_U32 => U32,
        TY_U64 => U64,
        TY_OPAQUE => OPAQUE,
        _ => return None,
    })
}
