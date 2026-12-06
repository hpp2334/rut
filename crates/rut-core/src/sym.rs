//! The symbol table: a string interner whose ids are the
//! compiler's universal name representation.
//!
//! [`IdentId`] replaces name `String`s everywhere a name is *compared* or
//! *keyed* — type names, field names, trait-method names, function names,
//! exports. Text survives only at the boundaries: module specifiers, host
//! binding names (`FuncCode.host`), string *values* (`ConstVal::Str`), and
//! the serialized name table.
//!
//! The interner pre-interns a fixed **well-known table**, so
//! ids `0..WELL_KNOWN.len()` mean the same name in every interner instance.
//! Special names (`self`, `Self`, `nil`, the primitive members, the
//! primitives) compare as `IdentId` equality — never by text:
//!
//! ```
//! use rut_core::{Interner, sym};
//! let mut i = Interner::default();
//! assert_eq!(i.intern("Self"), sym::SELF_TY); // already interned
//! assert_eq!(i.name(sym::ITERATE), "iterate");
//! ```

/// An interned name — an index into an [`Interner`]. Ids below
/// `WELL_KNOWN.len()` are the pre-interned well-known table and are
/// valid in *every* interner; ids above are instance-local.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct IdentId(pub u32);

/// String interner — names are indices, not `String` keys.
/// Append-only: a [`&str`] borrowed from [`Interner::name`] stays valid
/// for the interner's lifetime.
#[derive(Clone, Debug, PartialEq)]
pub struct Interner {
    names: Vec<Box<str>>,
    map: std::collections::HashMap<Box<str>, IdentId>,
}

impl Default for Interner {
    fn default() -> Self {
        Interner::new()
    }
}

impl Interner {
    /// A fresh interner with the well-known table pre-interned at ids
    /// `0..WELL_KNOWN.len()` — every instance agrees on those ids.
    pub fn new() -> Interner {
        let mut i = Interner {
            names: Vec::new(),
            map: std::collections::HashMap::new(),
        };
        for s in WELL_KNOWN {
            i.intern(s);
        }
        i
    }

    /// The first instance-local id (the well-known table's length).
    pub fn well_known_len(&self) -> u32 {
        WELL_KNOWN.len() as u32
    }

    pub fn intern(&mut self, s: &str) -> IdentId {
        if let Some(id) = self.map.get(s) {
            return *id;
        }
        let id = IdentId(self.names.len() as u32);
        let owned: Box<str> = s.into();
        self.names.push(owned.clone());
        self.map.insert(owned, id);
        id
    }

    /// Lookup — find an existing name's id; `None` when not interned.
    pub fn lookup(&self, s: &str) -> Option<IdentId> {
        self.map.get(s).copied()
    }

    pub fn name(&self, id: IdentId) -> &str {
        &self.names[id.0 as usize]
    }

    /// The interned names, in id order. Ids below [`Interner::well_known_len`]
    /// are the well-known table (never serialized).
    pub fn names(&self) -> &[Box<str>] {
        &self.names
    }

    /// Restore the instance-local tail interned by [`Interner::intern`]
    /// after [`Interner::well_known_len`] — the decode side of the binary
    /// name table.
    pub fn extend_tail<I: IntoIterator<Item = Box<str>>>(&mut self, tail: I) {
        for s in tail {
            self.intern(&s);
        }
    }

    /// Rewrite the instance-local tail's strings in id order, rebuilding
    /// the map — ids are preserved by construction (append-only, no
    /// dedup: the caller guarantees distinct outputs for distinct
    /// inputs). The compile-time symbol strip's rename step
    /// ([`crate::strip`]): every [`IdentId`] keeps meaning the same
    /// slot, only the text behind it changes.
    pub fn remap_tail(&mut self, f: impl Fn(&str) -> String) {
        let wk = self.well_known_len() as usize;
        for name in self.names[wk..].iter_mut() {
            *name = f(name).into_boxed_str();
        }
        self.map = self
            .names
            .iter()
            .enumerate()
            .map(|(i, n)| (n.clone(), IdentId(i as u32)))
            .collect();
    }
}

/// The well-known table — dense; a row's position IS its id (every
/// compiled module and every `sym::` constant below bakes the ids).
/// Stability is the binary VERSION gate: a bump renames nothing but
/// refuses every stale artifact, so rows whose conventions died are
/// deleted and the survivors renumber.
pub const WELL_KNOWN: &[&str] = &[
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
    // the Future-only vocabulary: the two
    // engine traits, the cx protocol members, and the standard host
    // set's names. Well-known so every interner agrees on the surface
    // names the weave and the driving loop share.
    "Future",               // FUTURE
    "RunContext",           // RUN_CONTEXT
    "yield",                // YIELD
    "checkpoint",           // CHECKPOINT
    "next_checkpoint",      // NEXT_CHECKPOINT
    "cancelled",            // CANCELLED
    "abort",                // ABORT
    "sleep",                // SLEEP
    "launch_future",        // LAUNCH_FUTURE
    "LaunchedFutureHandle", // LAUNCHED_FUTURE_HANDLE
    "__launch",             // LAUNCH_RAW
    "__abort",              // ABORT_RAW
    "__sleep",              // SLEEP_RAW
    "__sleep_yield",        // SLEEP_YIELD
    // the disposal surface (the cell-death contract): the engine-woven
    // trait and the context type its one member takes. Well-known so
    // every interner agrees on the surface names.
    "Disposal",        // DISPOSAL
    "DisposalContext", // DISPOSAL_CONTEXT
    // v20 — the marker vocabulary + the injected cx binding: the bracket
    // marker's contextual word (v31 retired `[iterable]`/`[constructor]`
    // — the row entries left with them, survivors renumbered dense) and
    // the resume-context name the weave binds in every async body.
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
    // resolves through `use core::{ .. }`). Appended at the END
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
    // (v36 — the `typeid`/`typeof` spellings died with the vocabulary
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
    // the type vocabulary's one spelling (v36 — `typeid` renamed): the
    // raw type-id word, a grammar keyword spellable only inside
    // core/core_host (the `__builtin_*` namespace law). Appended at the
    // END (interner ids are wire vocabulary — append-only, never
    // renumbered).
    "__builtin_typeof", // BUILTIN_TYPEOF
    // the static type question's ungated fn — `core::ty::is_same_type<T,
    // U>()` (the lir call-site fold keys on the well-known row + the
    // core-pkg origin). Appended at the END.
    "is_same_type", // IS_SAME_TYPE
];

/// The well-known symbols — ids into [`WELL_KNOWN`], meaningful in every
/// interner instance. Table and constants move together: when a row's
/// convention dies the row is deleted and the survivors renumber (the
/// binary VERSION gate carries the stability law), so every id below
/// names a live row.
///
/// Used as `rut_core::SELF` etc.
pub const SELF: IdentId = IdentId(0); // `self`
pub const SELF_TY: IdentId = IdentId(1); // `Self`
pub const NIL: IdentId = IdentId(2);
pub const ITERATE: IdentId = IdentId(3);
pub const LEN: IdentId = IdentId(4);
pub const SET: IdentId = IdentId(5);
pub const NEW: IdentId = IdentId(6);
pub const CODE: IdentId = IdentId(7);
pub const ENCODE: IdentId = IdentId(8);
pub const DECODE: IdentId = IdentId(9);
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
pub const ARRAY: IdentId = IdentId(24);
pub const OPAQUE: IdentId = IdentId(25);
/// The iteration contract's name — a type is iterable when it registers
/// `impl Iterable<E> for T` (the old `Iterator` spelling retired).
pub const ITERABLE: IdentId = IdentId(26);
pub const DOWNCAST: IdentId = IdentId(27);
pub const PANIC: IdentId = IdentId(28);
pub const MAKE_PTR: IdentId = IdentId(29);
pub const JOIN: IdentId = IdentId(30);
pub const FROM: IdentId = IdentId(31);
pub const ZEROED: IdentId = IdentId(32);
pub const FROM_CODE: IdentId = IdentId(33);
// core's numeric-method names (the integer prims' `primitive` bodies) + `NAN`, core's first const — well-known so every interner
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
pub const NAN: IdentId = IdentId(44);
// a copy escape hatch — `bytes.clone()` (`bytes.concat` is the
// other; every other binding shares its cell)
pub const CLONE: IdentId = IdentId(45);
// the StackTrace surface: the opt-in
// capture fn, the struct name, and its member contract —
// well-known so every interner agrees on the surface names
pub const CAPTURE_STACKTRACE: IdentId = IdentId(46);
pub const STACK_TRACE: IdentId = IdentId(47);
pub const NAME: IdentId = IdentId(48);
pub const LINE: IdentId = IdentId(49);
pub const COL: IdentId = IdentId(50);
pub const RENDER: IdentId = IdentId(51);
// the nullable's structural impl-target placeholder (`impl I for ?T`,
// the rut-json batch phase 1): the TyKind::Opt arm mirrors `Array` — a
// template target whose methods monomorphize per element instantiation.
// Compiler-internal interner name only (never a wire surface).
pub const OPT: IdentId = IdentId(52);
// the json-perf batch phase 2's general scan/classify surface: the `str`
// members `code_at`/`scan`/`starts_with` — well-known so every interner
// agrees on the surface names (the tokenizer primitives ANY parser
// wants; the engine never learns json)
pub const CODE_AT: IdentId = IdentId(53);
pub const SCAN: IdentId = IdentId(54);
pub const STARTS_WITH: IdentId = IdentId(55);
pub const PUSH: IdentId = IdentId(56);
pub const PUSH_CODE: IdentId = IdentId(57);
pub const FINISH: IdentId = IdentId(58);

// the weak-reference surface: the `Weak<T>` struct
// and its one member `upgrade()` (`docs/src/reference/weak-refs.md`)
pub const WEAK: IdentId = IdentId(59);
pub const UPGRADE: IdentId = IdentId(60);

// the async vocabulary (the Future-only landing)
pub const FUTURE: IdentId = IdentId(61);
pub const RUN_CONTEXT: IdentId = IdentId(62);
pub const YIELD: IdentId = IdentId(63);
pub const CHECKPOINT: IdentId = IdentId(64);
pub const NEXT_CHECKPOINT: IdentId = IdentId(65);
pub const CANCELLED: IdentId = IdentId(66);
pub const ABORT: IdentId = IdentId(67);
pub const SLEEP: IdentId = IdentId(68);
pub const LAUNCH_FUTURE: IdentId = IdentId(69);
pub const LAUNCHED_FUTURE_HANDLE: IdentId = IdentId(70);
pub const LAUNCH_RAW: IdentId = IdentId(71);
pub const ABORT_RAW: IdentId = IdentId(72);
pub const SLEEP_RAW: IdentId = IdentId(73);
pub const SLEEP_YIELD: IdentId = IdentId(74);

// the disposal surface (the cell-death contract): the engine calls
// `dispose` when a value of an implementing type reaches refcount zero,
// minting one `DisposalContext` per call — well-known so every interner
// agrees on the surface names
pub const DISPOSAL: IdentId = IdentId(75);
pub const DISPOSAL_CONTEXT: IdentId = IdentId(76);
// v20 — the marker vocabulary + the injected cx binding (v31 retired the
// `[iterable]`/`[constructor]` rows; the survivors renumbered dense, the
// binary VERSION gate carrying the stability law)
pub const DISPOSAL_MARKER: IdentId = IdentId(77);
pub const CX: IdentId = IdentId(78);
// the erasure box's inverse
pub const UNOPAQUE: IdentId = IdentId(79);
// the poison type's row name (the boot row's label — never a surface
// spelling; see the WELL_KNOWN tail)
pub const ERR: IdentId = IdentId(80);
// the bytes pair's fresh owned join — `bytes.concat(a, b)` (appended:
// ids are wire vocabulary)
pub const CONCAT: IdentId = IdentId(81);
// the codec family — `encode_utf8` / `decode_utf8` / `decode_utf8_lossy`
// (appended: ids are wire vocabulary)
pub const ENCODE_UTF8: IdentId = IdentId(82);
pub const DECODE_UTF8: IdentId = IdentId(83);
pub const DECODE_UTF8_LOSSY: IdentId = IdentId(84);
// The boot optionals' own row names — the `?` is part of the spelling
// (`?T` is a distinct type spelling, and the engine's string lookups
// derive frame/struct names from `type_name`, so the row must carry it).
pub const OPT_STR: IdentId = IdentId(85);
pub const OPT_BYTES: IdentId = IdentId(86);
pub const OPT_OPAQUE: IdentId = IdentId(87);
// (v36 — the `typeid`/`typeof` spellings died with the vocabulary
// amendment v3; the rows left the table, the survivors renumbered
// dense.)
// the float math surface — the `primitive f32`/`f64` bodies' member
// names (the float members' one lowering table is
// `crate::binary::float_member`); appended: ids are wire vocabulary
pub const SQRT: IdentId = IdentId(95);
pub const FLOOR: IdentId = IdentId(96);
pub const CEIL: IdentId = IdentId(97);
pub const ROUND: IdentId = IdentId(98);
pub const TRUNC: IdentId = IdentId(99);
pub const EXP: IdentId = IdentId(100);
pub const LN: IdentId = IdentId(101);
pub const LOG2: IdentId = IdentId(102);
pub const LOG10: IdentId = IdentId(103);
pub const SIN: IdentId = IdentId(104);
pub const COS: IdentId = IdentId(105);
pub const TAN: IdentId = IdentId(106);
pub const ASIN: IdentId = IdentId(107);
pub const ACOS: IdentId = IdentId(108);
pub const ATAN: IdentId = IdentId(109);
pub const SINH: IdentId = IdentId(110);
pub const COSH: IdentId = IdentId(111);
pub const TANH: IdentId = IdentId(112);
pub const POW: IdentId = IdentId(113);
pub const ATAN2: IdentId = IdentId(114);
pub const HYPOT: IdentId = IdentId(115);
pub const COPYSIGN: IdentId = IdentId(116);
pub const FMA: IdentId = IdentId(117);
pub const ABS: IdentId = IdentId(118);
pub const MIN: IdentId = IdentId(119);
pub const MAX: IdentId = IdentId(120);
pub const SIGNUM: IdentId = IdentId(121);
// the type vocabulary's one spelling (v36 — `typeid` renamed): the
// raw type-id word, spellable only inside core/core_host (the
// `__builtin_*` namespace law); appended: ids are wire vocabulary
pub const BUILTIN_TYPEOF: IdentId = IdentId(122);
// the static type question's ungated fn (`core::ty::is_same_type`);
// appended: ids are wire vocabulary
pub const IS_SAME_TYPE: IdentId = IdentId(123);
// the one-sequence law's removal member (`a.pop()`); appended: ids are
// wire vocabulary
pub const POP: IdentId = IdentId(88);
// the keyed primitive's head — appended at the END (interner ids are
// wire vocabulary)
pub const MAP: IdentId = IdentId(89);
// the keyed primitive's member surface (appended: ids are wire
// vocabulary)
pub const PUT: IdentId = IdentId(90);
pub const GET: IdentId = IdentId(91);
pub const HAS: IdentId = IdentId(92);
pub const REMOVE: IdentId = IdentId(93);
pub const WITH_CAPACITY: IdentId = IdentId(94);

/// The text of a well-known id, if it is one — the bridge back to text at
/// host-facing boundaries (e.g. mounting `core` into a `Session`).
pub fn text(id: IdentId) -> Option<&'static str> {
    WELL_KNOWN.get(id.0 as usize).copied()
}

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
pub fn primitive_name(id: crate::types::TypeId) -> Option<IdentId> {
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

#[cfg(test)]
mod tests {
    use super::*;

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

    #[test]
    fn remap_tail_preserves_ids_and_rebuilds_lookups() {
        let mut i = Interner::new();
        let point = i.intern("Point");
        let vec = i.intern("Vec");
        i.remap_tail(|s| format!("%{s}"));
        // ids preserved, text rewritten — lookups follow the new text
        assert_eq!(i.name(point), "%Point");
        assert_eq!(i.name(vec), "%Vec");
        assert_eq!(i.lookup("%Point"), Some(point));
        assert_eq!(i.lookup("%Vec"), Some(vec));
        assert_eq!(i.lookup("Point"), None);
        // the well-known range is untouched
        assert_eq!(i.name(crate::sym::ITERATE), "iterate");
        assert_eq!(i.lookup("iterate"), Some(crate::sym::ITERATE));
        // distinct inputs stay distinct outputs (the injective-closure law)
        assert_ne!(i.name(point), i.name(vec));
        // append-only after a remap: new interns never renumber
        let fresh = i.intern("Fresh");
        assert_eq!(i.name(fresh), "Fresh");
        assert!(fresh.0 > vec.0);
    }
}
