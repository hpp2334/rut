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
    "length",             // LEN
    "set",                // SET
    "new",                // NEW
    "code",               // CODE
    "encode",             // ENCODE
    "decode",             // DECODE
    "slice",              // SLICE
    "boolean",            // BOOL
    "string",             // STR
    "bytes",              // BYTES
    "float32",            // F32
    "float64",            // F64
    "int8",               // I8
    "int16",              // I16
    "int32",              // I32
    "int64",              // I64
    "uint8",              // U8
    "uint16",             // U16
    "uint32",             // U32
    "uint64",             // U64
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
    "column",             // COL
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
    // the erasure box's inverse: `unopaque::<T>(b) -> T` — the typed
    // recovery whose mismatch is the bad-cast trap (downcast is the
    // checked `?T` recovery).
    "unopaque", // UNOPAQUE
    // the poison type's row name (the tykind-err lane): the boot row's
    // label for a type annotation that failed to resolve. Never a
    // surface word — no source spelling resolves to it, user code
    // cannot name it; the checker mints the id directly (the next
    // lane's swap). Appended to the table (the table is dense — a
    // row's position IS its id).
    "<err>", // ERR
    // the bytes pair's fresh owned join: `bytes.concat(a, b)` — the
    // second materializing op beside `clone`. Appended to the table
    // (the table is dense — a row's position IS its id).
    "concat", // CONCAT
    // the codec family: the string↔bytes conversions as free fns — the
    // `string.encode`/`bytes.decode` members' named, import-gated
    // replacements (the ambient-vocabulary law: `prelude` is
    // vocabulary, gated `pub` is action; a conversion a program CALLS
    // resolves through `use builtin::{ .. }`). Appended to the table
    // (the table is dense — a row's position IS its id).
    "encode_utf8",       // ENCODE_UTF8
    "decode_utf8",       // DECODE_UTF8
    "decode_utf8_lossy", // DECODE_UTF8_LOSSY
    // the boot optionals' row names (the `?` is the spelling)
    "?string", // OPT_STR
    "?bytes",  // OPT_BYTES
    "?opaque", // OPT_OPAQUE
    // the one-sequence law's removal member: `a.pop()` on the growable
    // `[T]`. Appended to the table (the table is dense — a row's
    // position IS its id).
    "pop", // POP
    // the keyed primitive's head — `map<K, V>` is the language's boot
    // vocabulary, never a package name
    "map", // MAP
    // the keyed primitive's member surface — appended to the table
    // (the table is dense — a row's position IS its id)
    "put",           // PUT
    "get",           // GET
    "has",           // HAS
    "remove",        // REMOVE
    "with_capacity", // WITH_CAPACITY
    // (v37 — the `typeid`/`typeof` spellings died with the vocabulary
    // amendment v3: the raw id word is `__builtin_typeof` now, the
    // type-position `typeof` lane is gone; the rows left the table,
    // the survivors renumbered dense — the v32 deletion precedent.)
    // the float math surface — the `primitive float32`/`float64` bodies' 27
    // member names (the members the engine lowers to the per-width
    // `Nat` rows; `float_member` is the table). Well-known so every
    // interner agrees on the method-table keys, like the integers'
    // numeric-method block above. Appended to the table (the table is
    // dense — a row's position IS its id).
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
    // core/core_host (the `__builtin_*` namespace law). Appended to the
    // table (the table is dense — a row's position IS its id).
    "__builtin_typeof", // BUILTIN_TYPEOF
    // the static type question's ungated fn — `core::ty::is_same_type::<T,
    // U>()` (the lir call-site fold keys on the well-known row + the
    // core-pkg origin). Appended to the table.
    "is_same_type", // IS_SAME_TYPE
    // Phase 5 — the structural family tags + the value-type row: rows
    // named by family id, never by a synthesized spelling (the table
    // is dense — a row's position IS its id).
    "Value",       // VALUE
    "Tuple",       // TUPLE
    "[interface]", // IFACE_OBJ
    "#cell",       // CELL
    "function",    // FN
    "capture",     // CAPTURE
    "to_int",      // TO_INT
    // the crossing optionals' row names (the one-lane-table law): the
    // boot `?T` lane of every crossing elem, the `?` part of the
    // spelling like the three answer rows above. Appended to the table
    // (the table is dense — a row's position IS its id).
    "?uint8",   // OPT_U8
    "?uint16",  // OPT_U16
    "?uint32",  // OPT_U32
    "?uint64",  // OPT_U64
    "?int8",    // OPT_I8
    "?int16",   // OPT_I16
    "?int32",   // OPT_I32
    "?int64",   // OPT_I64
    "?float32", // OPT_F32
    "?float64", // OPT_F64
    "?boolean", // OPT_BOOL
    // the launcher's surface names (the parked-stack law): `builtin`'s
    // seven package-private launcher rows the typed async surface
    // lowers through — the engine's own async vocabulary
    // (`launch`, `abort`, `sleep`, `race2`, `race_all`, `completer`,
    // `resolve`; `abort` and `sleep` ride the rows above). Appended to
    // the table (the table is dense — a row's position IS its id).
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
/// Used as `rut_ast::sym::SELF` etc.
pub const SELF: IdentId = IdentId(0); // `self`
pub const SELF_TY: IdentId = IdentId(1); // `Self`
pub const NIL: IdentId = IdentId(2);
pub const LEN: IdentId = IdentId(4);
pub const NEW: IdentId = IdentId(6);
pub const SLICE: IdentId = IdentId(10);
pub const BOOL: IdentId = IdentId(11);
pub const STR: IdentId = IdentId(12);
pub const BYTES: IdentId = IdentId(13);
pub const F32: IdentId = IdentId(14);
pub const F64: IdentId = IdentId(15);
pub const I8: IdentId = IdentId(16);
pub const I16: IdentId = IdentId(17);
pub const I32: IdentId = IdentId(18);
pub const I64: IdentId = IdentId(19);
pub const U8: IdentId = IdentId(20);
pub const U16: IdentId = IdentId(21);
pub const U32: IdentId = IdentId(22);
pub const U64: IdentId = IdentId(23);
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
pub const WRAPPING_ADD: IdentId = IdentId(34);
pub const WRAPPING_SUB: IdentId = IdentId(35);
pub const WRAPPING_MUL: IdentId = IdentId(36);
pub const WRAPPING_SHL: IdentId = IdentId(37);
pub const SATURATING_ADD: IdentId = IdentId(38);
pub const SATURATING_SUB: IdentId = IdentId(39);
pub const SATURATING_MUL: IdentId = IdentId(40);
pub const CHECKED_ADD: IdentId = IdentId(41);
pub const CHECKED_SUB: IdentId = IdentId(42);
pub const CHECKED_MUL: IdentId = IdentId(43);
// the json-perf batch phase 2's general scan/classify surface: the `string`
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

// the erasure box's inverse
pub const UNOPAQUE: IdentId = IdentId(70);
// the poison type's row name (the boot row's label — never a surface
// spelling; see the WELL_KNOWN tail)
pub const ERR: IdentId = IdentId(71);
// the bytes pair's fresh owned join — `bytes.concat(a, b)` (the table
// is dense — a row's position IS its id)
pub const CONCAT: IdentId = IdentId(72);
// The boot optionals' own row names — the `?` is part of the spelling
// (`?T` is a distinct type spelling, and the engine's string lookups
// derive frame/struct names from `type_name`, so the row must carry it).
pub const OPT_STR: IdentId = IdentId(76);
pub const OPT_BYTES: IdentId = IdentId(77);
pub const OPT_OPAQUE: IdentId = IdentId(78);
// (v37 — the `typeid`/`typeof` spellings died with the vocabulary
// amendment v3; the rows left the table, the survivors renumbered
// dense.)
// the float math surface — the `primitive float32`/`float64` bodies' member
// names (the compiler's primitive float-member table is the one
// lowering table); the table is dense — a row's position IS its id
pub const SQRT: IdentId = IdentId(86);
pub const FLOOR: IdentId = IdentId(87);
pub const CEIL: IdentId = IdentId(88);
pub const ROUND: IdentId = IdentId(89);
pub const TRUNC: IdentId = IdentId(90);
pub const EXP: IdentId = IdentId(91);
pub const LN: IdentId = IdentId(92);
pub const LOG2: IdentId = IdentId(93);
pub const LOG10: IdentId = IdentId(94);
pub const SIN: IdentId = IdentId(95);
pub const COS: IdentId = IdentId(96);
pub const TAN: IdentId = IdentId(97);
pub const ASIN: IdentId = IdentId(98);
pub const ACOS: IdentId = IdentId(99);
pub const ATAN: IdentId = IdentId(100);
pub const SINH: IdentId = IdentId(101);
pub const COSH: IdentId = IdentId(102);
pub const TANH: IdentId = IdentId(103);
pub const POW: IdentId = IdentId(104);
pub const ATAN2: IdentId = IdentId(105);
pub const HYPOT: IdentId = IdentId(106);
pub const COPYSIGN: IdentId = IdentId(107);
pub const FMA: IdentId = IdentId(108);
pub const ABS: IdentId = IdentId(109);
pub const MIN: IdentId = IdentId(110);
pub const MAX: IdentId = IdentId(111);
pub const SIGNUM: IdentId = IdentId(112);
// the type vocabulary's one spelling (v37 — `typeid` renamed): the
// raw type-id word, spellable only inside core/core_host (the
// `__builtin_*` namespace law); the table is dense — a row's position
// IS its id
pub const BUILTIN_TYPEOF: IdentId = IdentId(113);
// the static type question's ungated fn (`core::ty::is_same_type`);
// the table is dense — a row's position IS its id
pub const IS_SAME_TYPE: IdentId = IdentId(114);
// the one-sequence law's removal member (`a.pop()`); the table is
// dense — a row's position IS its id
pub const POP: IdentId = IdentId(79);
// the keyed primitive's head — the table is dense (a row's position
// IS its id)
pub const MAP: IdentId = IdentId(80);
// the keyed primitive's member surface (the table is dense — a row's
// position IS its id)
pub const PUT: IdentId = IdentId(81);
pub const GET: IdentId = IdentId(82);
pub const HAS: IdentId = IdentId(83);
pub const REMOVE: IdentId = IdentId(84);
pub const WITH_CAPACITY: IdentId = IdentId(85);
// Phase 5 — the structural family tags + the value-type row.
pub const VALUE: IdentId = IdentId(115);
pub const TUPLE: IdentId = IdentId(116);
pub const IFACE_OBJ: IdentId = IdentId(117);
pub const CELL: IdentId = IdentId(118);
pub const FN: IdentId = IdentId(119);
// the intrinsic table spellings + the enum helper name (the table is
// dense — a row's position IS its id)
pub const CAPTURE: IdentId = IdentId(120);
pub const TO_INT: IdentId = IdentId(121);
// the crossing optionals' row names (the one-lane-table law): the boot
// `?T` lane of every crossing elem — the table is dense (a row's
// position IS its id)
pub const OPT_U8: IdentId = IdentId(122);
pub const OPT_U16: IdentId = IdentId(123);
pub const OPT_U32: IdentId = IdentId(124);
pub const OPT_U64: IdentId = IdentId(125);
pub const OPT_I8: IdentId = IdentId(126);
pub const OPT_I16: IdentId = IdentId(127);
pub const OPT_I32: IdentId = IdentId(128);
pub const OPT_I64: IdentId = IdentId(129);
pub const OPT_F32: IdentId = IdentId(130);
pub const OPT_F64: IdentId = IdentId(131);
pub const OPT_BOOL: IdentId = IdentId(132);
// the launcher's surface names (`builtin`'s seven package-private launcher
// rows); the table is dense — a row's position IS its id
pub const LAUNCH: IdentId = IdentId(133);
pub const RACE2: IdentId = IdentId(134);
pub const RACE_ALL: IdentId = IdentId(135);
pub const COMPLETER: IdentId = IdentId(136);
pub const RESOLVE: IdentId = IdentId(137);
// existing rows surfaced as symbolic ids for the intrinsic table / VM
pub const STACK_TRACE: IdentId = IdentId(47);
pub const NAME: IdentId = IdentId(48);
pub const LINE: IdentId = IdentId(49);
pub const COL: IdentId = IdentId(50);
pub const RENDER: IdentId = IdentId(51);
pub const UPGRADE: IdentId = IdentId(60);
pub const ENCODE_UTF8: IdentId = IdentId(73);
pub const DECODE_UTF8: IdentId = IdentId(74);
pub const DECODE_UTF8_LOSSY: IdentId = IdentId(75);
// the structural family tags already in the table (Phase 5 uses their
// well-known ids as the family identity for array/opt rows).
pub const ARRAY: IdentId = IdentId(24);
pub const OPT: IdentId = IdentId(52);
