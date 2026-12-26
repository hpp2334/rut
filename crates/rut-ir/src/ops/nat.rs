/// Internal natives reached via `CallNat` — things rut
/// spells with a name are natives, never ops (str/concat, `[T]`'s named API,
/// the host print sink).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Nat {
    /// per-type formatting (the `f""` desugaring)
    Str,
    /// str.concat(parts...)
    Concat,
    StrLen, // s.len() — the codepoint count
    ArrLen, // Array<T>.len()/bytes.len() — the heap sequence's runtime length
    /// join every element of an `Array<str>` (one sizing pass, one alloc)
    StrJoin,
    /// `s.slice(from, to)` — an O(1) view into the string's octets:
    /// codepoint-indexed bounds, byte offsets inside
    StrSlice,
    /// `v.slice(from, to)` — an O(1) array share:
    /// recv = the array, args = [from, to, live_len]; the result is an
    /// ordinary array cell sharing the receiver's block (a write copies
    /// the window out first)
    ArrSlice,
    /// `StackTrace::capture`: the
    /// frame walk — RAW frames into a fresh `StackTrace` cell at dst,
    /// no recv, no args
    CaptureTrace,
    /// `StackTrace.len(self)` — the frame count (O(1))
    TraceLen,
    /// `StackTrace.name(self, i)` — frame i's function name, resolved
    /// lazily against the loaded program's interner
    TraceName,
    /// `StackTrace.line(self, i)` — frame i's call-site line (0 when
    /// stripped)
    TraceLine,
    /// `StackTrace.col(self, i)` — frame i's call-site column (0 when
    /// stripped)
    TraceCol,
    /// `StackTrace.render(self)` — the symbolication string,
    /// one whole-trace pass
    TraceRender,
    /// `s.starts_with(head)` — the prefix test at the string's start,
    /// compared host-side (no per-char str cells)
    StrStartsWith,
    /// `str.from_code(n)` — the 1-codepoint `str` for codepoint `n`
    /// (the char exorcism: the old `Nat::Str` char arm keyed on the now
    /// dead `PrimTy::Char` static type; the codepoint rides a plain u32
    /// register, so the native says what it is)
    StrFromCode,
    /// `bytes.concat(a, b)` — the fresh owned join: concatenation
    /// materializes, both operands' window bytes copy out (views
    /// flatten to owned). recv = the first operand, args = [the
    /// second], dst = the fresh buffer. Appended LAST — nat tags are
    /// positional (`as u8` is the wire encoding; v19's shift law).
    /// The copy escapes retired with the ambient-vocabulary flip: the
    /// old `Nat::BytesClone` (the `b.clone()` member) and `Nat::StrScan`
    /// (the fused json tokenizer scan) left the enum mid-run and every
    /// later tag shifted down — the v28 bump refuses the artifacts that
    /// carry the old tags.
    BytesConcat,
    /// `decode_utf8_lossy(b) -> str` — the lossy decode: invalid bytes
    /// yield U+FFFD, one replacement per maximal invalid subsequence
    /// (`String::from_utf8_lossy`'s law). recv = the bytes,
    /// no args, dst = the fresh str. Appended LAST — nat tags are
    /// positional (`as u8` is the wire encoding; v19's shift law).
    /// (The strict decode rides `Op::DecodeUtf8` — it needs the error
    /// channel, and an op carries its type.)
    DecodeUtf8Lossy,
    /// `a.push(v)` on a growable `[T]` — append + grow: the receiver is
    /// the array cell, args = [the element], dst = a dead nil temp. A
    /// ref element is retained by the native; growth is charged against
    /// the heap budget and keeps `CellVal::bytes` in sync. Appended LAST
    /// — nat tags are positional (`as u8` is the wire encoding; v19's
    /// shift law).
    ArrPush,
    /// `a.pop()` on a growable `[T]` — remove last; empty traps. recv =
    /// the array cell, no args, dst = the removed element (a ref is
    /// transferred to the caller; the primitive-optional store mints a
    /// proper `?prim`). Appended LAST — nat tags are positional (`as u8`
    /// is the wire encoding; v19's shift law).
    ArrPop,
    // ---- the keyed table `map<K, V>` family (appended LAST: nat tags
    // are positional; the wire encodes `as u8`). The construction and
    // the pair walk are OPS — `Op::MapNew`/`Op::MapEntries`: an op
    // carries its type, a native carries values. ---------------------
    /// insert or replace — argv `[key]` (unit map) or `[key, val_box]`;
    /// `dst` answers `newly`
    TablePut,
    /// lookup — argv `[key]`; `dst` is the stored `?V` box, null on a miss
    TableGet,
    /// membership — argv `[key]`; `dst` is bool
    TableHas,
    /// remove — argv `[key]`; `dst` answers whether it was present
    TableRemove,
    /// live entry count — `dst` is i32
    TableLen,
    // ---- the float math surface (appended LAST: nat tags are
    // positional; the wire encodes `as u8`) --------------------------
    // 27 members × two widths: `F64Sqrt..F64Signum` then the f32
    // twins. Per-width because the f32 slot is WIDENED at rest (a
    // register holds an f64) — the width rides the op, never the
    // value, exactly the `AddF { prim }` law. The one execution home
    // is `rut-vm`'s `native/float.rs`; the one lowering table is
    // `rut_ir::primitives::float_member`.
    /// `x.sqrt()` through `x.signum()` — the f64 rows: the Rust method
    /// on the widened slot (`pow` → `powf`, `fma` → `mul_add`,
    /// `signum` keeps the JS `Math.sign` law). recv = the receiver,
    /// args = the member's operand tail, `dst` is the f64 answer.
    F64Sqrt,
    F64Floor,
    F64Ceil,
    F64Round,
    F64Trunc,
    F64Exp,
    F64Ln,
    F64Log2,
    F64Log10,
    F64Sin,
    F64Cos,
    F64Tan,
    F64Asin,
    F64Acos,
    F64Atan,
    F64Sinh,
    F64Cosh,
    F64Tanh,
    /// `x.pow(y)` — `f64::powf(y)`
    F64Pow,
    /// `x.atan2(y)` — the receiver is the `y` of `atan2(y, x)`
    /// (`f64::atan2(y)`; the old host row's operand order)
    F64Atan2,
    F64Hypot,
    F64Copysign,
    /// `x.fma(y, z)` — `x.mul_add(y, z)`
    F64Fma,
    F64Abs,
    F64Min,
    F64Max,
    /// JS `Math.sign` law: ±0 stay 0, NaN passes through
    F64Signum,
    /// the f32 twins: the same members, computed through the `f32`
    /// method and stored WIDENED (read the slot, round through `f32`,
    /// `Slot::float` the widened answer — the arithmetic law)
    F32Sqrt,
    F32Floor,
    F32Ceil,
    F32Round,
    F32Trunc,
    F32Exp,
    F32Ln,
    F32Log2,
    F32Log10,
    F32Sin,
    F32Cos,
    F32Tan,
    F32Asin,
    F32Acos,
    F32Atan,
    F32Sinh,
    F32Cosh,
    F32Tanh,
    F32Pow,
    F32Atan2,
    F32Hypot,
    F32Copysign,
    F32Fma,
    F32Abs,
    F32Min,
    F32Max,
    F32Signum,
    // ---- the future vocabulary (appended LAST: nat tags are
    // positional; the wire encodes `as u8`). Named vocabulary are
    // natives; the shape-carrying mints are OPS (`Op::MakeFuture*`,
    // `Op::Await`, `Op::HostFuture` — an op carries its type, a native
    // carries values). recv = `CallNat.recv`, args = the pooled span. --
    /// `launch(f)` — recv: the future. A cold body gets its own task, a
    /// cold race starts, a source-driven future is a no-op; anything
    /// settled or task-driven traps (one driver, any waiters).
    FutureLaunch,
    /// `abort(f)` — recv: the future; `dst` answers `true` iff it was
    /// unsettled (the cancel cascades: parked stack unwind, waiters
    /// woken cancelled).
    FutureAbort,
    /// `sleep(ms)` — recv: `ms` (u32); `dst` is a `Future<nil>` timer
    /// future armed at `now_ms + max(ms, 1)` (`sleep(0)` is
    /// `sleep(1)` — a real yield).
    Sleep,
    /// `race2(a, b)` — recv `a`, args `[b]`; `dst` is a cold
    /// `Future<u32>` race (first-ready wins, the losers cancelled).
    Race2,
    /// `race_all(futs)` — recv: the `[Future<T>]` cell; `dst` is a cold
    /// race. An empty cohort traps.
    RaceAll,
    /// `completer<T>()` — no operands; `dst` is a RUNNING manual
    /// `Future<T>` (`T` is `dst`'s declared element) — the mint half of
    /// the resolver pair.
    CompleterNew,
    /// `resolve(f, v)` — recv `f`, args `[v]`; `dst` answers `true`
    /// iff `f` was a pending manual future (one resolve).
    CompleterResolve,
}
