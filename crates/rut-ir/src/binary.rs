//! Module binary — versioned, deterministic, hash-stable
//! serialization of the linked module. v1 links a single module: type ids
//! in the binary are program-global (link-time rebase, lands
//! with multi-module).
//!
//! `RUTC` is the compiler/VM VALUE wire — and the wasm handoff. It is
//! never a file artifact and never a `.rutbundle` member: the code is
//! source-only, so this encoding crosses a process or a wasm boundary,
//! it does not ride a package.

use crate::ops::*;
use crate::sym::{self, IdentId, Interner};
use crate::types::{FieldInfo, FieldVis, PrimTy, Repr, RutType, TyKind, TypeId, TypeTable};

// ---- the loaded program ----

#[derive(Clone, Debug, PartialEq)]
pub struct IfaceMethod {
    pub name: IdentId,
    /// the full signature — a receiver member's `params[0]` IS the
    /// receiver (the interface's own object type); a static member
    /// spells plain parameters only
    pub params: Vec<TypeId>,
    pub ret: TypeId,
    /// the member is `async` (a behavior flag — the impl-head check
    /// reads it)
    pub is_async: bool,
}

#[derive(Clone, Debug)]
pub struct IfaceDesc {
    pub name: IdentId,
    pub methods: Vec<IfaceMethod>,
}

#[derive(Clone, Debug)]
pub struct FuncCode {
    pub name: IdentId,
    /// the full parameter list — a method's `params[0]` IS the receiver
    pub params: Vec<TypeId>,
    pub ret: TypeId,
    pub n_captures: u32,
    pub regs: Vec<TypeId>,
    /// operand pool: the variadic `Reg` lists the ops address
    /// by `(off, argc)` span — append-only, build-time deduplicated
    pub argv: Vec<Reg>,
    /// branch-table pool: `BrTable` arms, addressed by `(off, count)`
    pub labels: Vec<Label>,
    pub code: Vec<Op>,
    /// pc → source byte offset (symbolication data)
    pub spans: Vec<(u32, u32)>,
    /// pc → (line, col) — the symbolication positions, PARALLEL
    /// to `spans` entry-for-entry (emit order = pc order; the passes
    /// preserve the pairing, and `pos` is filled AFTER them, at the
    /// driver, while the module source is in hand). Resolved 1-based;
    /// `0`/empty = stripped — symbolication degrades to pc-only text.
    pub pos: Vec<(u32, u32)>,
    /// host-function binding: `Some(id)` when the
    /// function has no rut body — `Op::Call` dispatches to the embedder's
    /// impl registered under `interner.name(id)` (the ONE name kind that
    /// is an id, like every other name in the program; the `Option` is
    /// the body-vs-thunk discriminant, not optional data).
    pub host_id: Option<IdentId>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ConstVal {
    I64(i64),
    F64(f64),
    Bool(bool),
    Str(String),
    /// a `typeid T` constant — a module-local `TypeId` at rest, rebased
    /// to the global type table at link
    TypeId(TypeId),
}

/// The declaration's linkage as it rides an export row (v39). `Plain` is
/// an ordinary source declaration; `Host` is the embedder's linkage
/// (`host.is_some()` still marks the registration row); `Intrinsic` is
/// the engine's — the declaring package implements it and the consumer
/// lowers the call site from this flag.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Linkage {
    Plain = 0,
    Host = 1,
    Intrinsic = 2,
}

impl Linkage {
    /// The wire byte's meaning; a bad tag is a decode error.
    pub fn from_tag(t: u8) -> Option<Linkage> {
        match t {
            0 => Some(Linkage::Plain),
            1 => Some(Linkage::Host),
            2 => Some(Linkage::Intrinsic),
            _ => None,
        }
    }
}

/// One exported function in a module's exports: the usable name, its
/// signature, and its module-local id. Names are
/// [`IdentId`]s into the exports' own [`ModuleExports::names`] interner —
/// the exports are self-contained and cross modules intact.
#[derive(Clone, Debug, PartialEq)]
pub struct ExportedFn {
    pub name: IdentId,
    pub params: Vec<TypeId>,
    pub ret: TypeId,
    /// module-local function id (the exporter's)
    pub local: u32,
    /// the fn id's unit scope: `None` — the exporter's own scope
    /// (ordinary rows); `Some(s)` — the DECLARING unit of a `pub use`
    /// re-export row. The row's `(scope, local)` is the declaring
    /// fn's identity; the consumer binds it and `ensure`s that unit.
    pub scope: Option<crate::id::ScopeId>,
    /// `host async fn` — the host future lane: the importing compiler
    /// weaves the call into a cold engine-woven Future frame whose row
    /// family (`{host}__start`/`__yield`/`__take`/`__cancel`) the
    /// embedder registers. Only decl/native modules set it (host rows
    /// only); regular fn exports never cross async.
    pub is_async: bool,
    /// the row's registration name (`<scope>::<name>`, an
    /// [`Interner`] id into these exports) — decl/native modules only.
    /// The compiler derives the minted row family's host ids from it,
    /// so the embedder's `register_async!` names stay the one source
    /// of truth. `None` on ordinary fn exports.
    pub host: Option<IdentId>,
    /// the row's declared TYPE parameters (`pub host fn f<T>()`) —
    /// the compiler's own lane: the call spelling validates their
    /// count and the argv leads with one linked type id per parameter,
    /// so the wire `params` stay concrete (the crossing set). Zero on
    /// every value-only row.
    pub type_params: u32,
    /// the re-export's ORIGIN is the declaring pkg's manifest-gated
    /// surface (`core::reflect`): the importing unit binds the row
    /// only when its OWN manifest declares the capability (the
    /// `builtin` gate's origin law — a re-export is the declared door,
    /// whatever spelling imports it). False on every other row.
    pub gated_origin: bool,
    /// the declaration's linkage (v39) — `Intrinsic` marks the engine's
    /// bodyless export rows; the consumer lowers them from the table.
    pub linkage: Linkage,
}

/// One exported constant in a module's exports — core's `math::PI` and
/// friends. `bits` is the raw scalar payload (f64 bits, i64 bits, …) the
/// using module materializes with `ConstRaw`.
#[derive(Clone, Debug, PartialEq)]
pub struct ExportedConst {
    pub name: IdentId,
    pub ty: TypeId,
    pub bits: u64,
}

/// One exported type: its usable name and module-local id.
#[derive(Clone, Debug, PartialEq)]
pub struct ExportedType {
    pub name: IdentId,
    /// local id within the exporter's own type block
    pub local: u32,
    /// a generic template (`Box<T>`): the consumer does not monomorphize
    /// it locally — it binds the template, instantiates a mirror row, and
    /// REQUESTS the instantiation from the declaring package (whose unit
    /// compiles the bodies). The template's field descriptors ride the
    /// carried type block with `#<param>` placeholder leaves, so the
    /// consumer can lay the instantiation out without the body.
    pub is_generic: bool,
    /// the generic parameters in declaration order — the positional key
    /// a consumer's `Vec<i64>` spells its arguments against
    pub params: Vec<IdentId>,
    /// the id's scope: `None` — the exporter's own scope (ordinary rows);
    /// `Some(s)` — an explicit one. A transparent alias to a BOOT type
    /// (`pub type Meters = i64;`) points at the shared boot
    /// table: its id needs no rebase, so the row spells scope 0. A
    /// `pub use` re-export row spells the DECLARING unit's scope.
    pub scope: Option<crate::id::ScopeId>,
    /// the DECLARING package's mount key for a GENERIC row (the owner
    /// an instantiation request routes to): `None` — the exporter owns
    /// it (ordinary rows); `Some(name)` — a `pub use` re-export row
    /// names the unit that compiled the template, never the
    /// re-exporter.
    pub owner: Option<IdentId>,
    /// the head's crossable declared impl rows: interface-object TypeIds
    /// (the stated contract — the consumer proves nothing structurally)
    pub impls: Vec<TypeId>,
    /// the re-export's ORIGIN is the declaring pkg's manifest-gated
    /// surface (`core::reflect`) — the same origin law [`ExportedFn`]'s
    /// `gated_origin` spells; the importing unit binds the row only
    /// when its OWN manifest declares the capability.
    pub gated_origin: bool,
    /// the declaration's linkage (v39) — a type's members inherit it;
    /// `Intrinsic` types carry the engine's private hidden slot.
    pub linkage: Linkage,
}

/// One exported trait declaration (trait impls may live in
/// any module, so every module publishes the ifaces it declares): the
/// name, its generic parameter count, and the resolved method signatures.
/// `local` is the trait's index in the exporter's own trait table — the
/// key `TyKind::IfaceObj` ids inside carried type descriptors resolve
/// under.
#[derive(Clone, Debug, PartialEq)]
pub struct ExportedIface {
    /// the exporter's trait-table index
    pub local: u32,
    pub name: IdentId,
    /// generic parameters (`trait Foo<T>`) — the trait's signatures are
    /// only meaningful per instantiation, so a generic trait's methods
    /// carry the `#<param>` placeholder shapes here and every
    /// instantiation mints from them where it is used (an impl head, a
    /// type position); the orphan rule — not genericity — is the one
    /// cross-module impl restriction
    pub generics: usize,
    pub methods: Vec<IfaceMethod>,
}

/// One exported struct's inherent-method rows (the linkable-classes
/// phase): `(struct row → method name → fn local + signature)`. The
/// struct row is packed in the exporter's table — a plain struct's own
/// row, a generic struct's TEMPLATE row (signatures spell the
/// `#<param>` placeholder rows; the consumer substitutes per
/// instantiation and REQUESTS the bodies from the owner). Struct
/// methods (no receiver) and instance methods ride the same row list;
/// `params` IS the full signature — a receiver member's `params[0]` IS
/// the receiver (the struct's self row: the struct's own row, or the
/// `#Self` placeholder for a generic).
#[derive(Clone, Debug, PartialEq)]
pub struct ExportedInherent {
    /// the struct's type id, packed in the exporter's table
    pub target: TypeId,
    /// the methods: the full signature (receiver included when the
    /// member bears `self`), return, fn local
    pub methods: Vec<ExportedMethod>,
}

/// One inherent method row of [`ExportedInherent`].
#[derive(Clone, Debug, PartialEq)]
pub struct ExportedMethod {
    pub name: IdentId,
    /// the full signature — a receiver member's `params[0]` IS the
    /// receiver
    pub params: Vec<TypeId>,
    pub ret: TypeId,
    /// the exporter's module-local fn id (a plain struct: the one
    /// compiled body; a generic struct: zero — bodies are per
    /// instantiation and ride the request machinery)
    pub local: u32,
    /// a generic method's own type parameters (`store.source<T>`) —
    /// the call site substitutes and the bodies ride the request
    /// machinery; empty for plain methods
    pub generics: Vec<IdentId>,
    /// the engine-designated slot the member fills, if any (v20): the
    /// closed marker set, engine-owned — 0 none, 1 `[disposal]`. The
    /// consumer's disposal path reads THIS, never a per-(type × trait)
    /// lookup. (The v20 codes 2 `[iterable]` and 3 `[constructor]` are
    /// WITHDRAWN (v31), never re-meaninged — the designated-member law
    /// they rode is gone.)
    pub marker: u8,
}

/// The marker wire codes of [`ExportedMethod::marker`].
pub const MARKER_NONE: u8 = 0;
pub const MARKER_DISPOSAL: u8 = 1;

/// One exported GENERIC function (`pub fn decode_json<T>(..)`): the
/// usable name, its generic parameters in order, and the
/// placeholder-spelled signature (params/ret carry the `#<param>`
/// rows). A generic fn's body exists per argument list only — the
/// consumer mints the mirror instantiation and requests the body from
/// the owner, exactly like a generic struct's methods.
#[derive(Clone, Debug, PartialEq)]
pub struct ExportedGenericFn {
    pub name: IdentId,
    /// the generic parameters, in declaration order
    pub params: Vec<IdentId>,
    /// argument types, placeholder rows spelled
    pub args: Vec<TypeId>,
    pub ret: TypeId,
    /// the DECLARING package's mount key for a `pub use` re-export row
    /// (the owner an instantiation request routes to): `None` — the
    /// exporter owns the body (ordinary rows); `Some(name)` — the
    /// re-exporter names the unit that compiled the template.
    pub owner: Option<IdentId>,
    /// the re-export's ORIGIN is the declaring pkg's manifest-gated
    /// surface (`core::reflect`) — the same origin law [`ExportedFn`]'s
    /// `gated_origin` spells; the importing unit binds the row only
    /// when its OWN manifest declares the capability.
    pub gated_origin: bool,
}

/// One exported GENERIC body's template row (v22): the placeholder
/// compilation a generic-owning package ships INSIDE its binary, so a
/// consumer-spelled shape (`decode_json<Todo>` — a request the pack-time
/// closure never saw) monomorphizes at link by id substitution. The row
/// is the INDEX — the body itself is an ordinary `FuncCode` appended
/// after the module's functions (`fid`), compiled once at pack against
/// the `#<param>` placeholder rows (`param_rows`, declaration order).
#[derive(Clone, Debug, PartialEq)]
pub struct TemplateRow {
    pub kind: TemplateKind,
    /// the `#<param>` placeholder rows, in declaration order — the
    /// substitution source the link lane maps onto a request's args
    pub param_rows: Vec<TypeId>,
    /// the bound names from `requires` (diagnostics only)
    pub bounds: Vec<IdentId>,
    /// the appended FuncCode (>= the template window's first fid)
    pub fid: u32,
}

/// Which decl a [`TemplateRow`] compiles: a free generic fn or a
/// method (a generic struct's member, or a generic method on a plain
/// struct — `data` names the struct).
#[derive(Clone, Debug, PartialEq)]
pub enum TemplateKind {
    Free { name: IdentId },
    Method { data: IdentId, name: IdentId },
}

/// One bound-member placeholder call inside a template body (v22): a
/// member the placeholder row itself cannot name (`T::decode(r)` /
/// `v.encode(w)`). The template's call aims at a bodyless stub (`fid`);
/// the link-side materialization resolves the stub against the concrete
/// argument's own inherent surface and rewrites the operand. `param` is
/// the placeholder row the call dispatches on (a template window row —
/// the substitution maps it to the concrete argument).
#[derive(Clone, Debug, PartialEq)]
pub struct TemplateStub {
    /// the bodyless placeholder fn the template's call aims at
    pub fid: u32,
    /// the template parameter placeholder row the call dispatches on
    pub param: TypeId,
    /// the member name (`decode`, `encode`, ..)
    pub member: IdentId,
}

/// The exports a module publishes — its export record: the exported
/// rows and the carried type descriptors a using module binds against.
/// Names are [`IdentId`]s into the exports' own
/// [`ModuleExports::names`] interner — including the names inside the
/// carried [`RutType`] descriptors — so exports cross modules without
/// a lookup context.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ModuleExports {
    /// the name context for every name in these exports (including
    /// `types`' descriptors); starts with the well-known table
    pub names: Interner,
    pub funcs: Vec<ExportedFn>,
    /// exported constants (a lib's `pub const` literal rows — core's
    /// `math`; host surfaces carry none)
    pub consts: Vec<ExportedConst>,
    /// the exporter's non-boot type descriptors, verbatim; ids inside are
    /// packed with the exporter's scope
    pub types: Vec<crate::types::RutType>,
    /// scope -> local offset inside `types` for each block it carries
    pub scope_blocks: Vec<(crate::id::ScopeId, u32)>,
    /// exported (pub) type names
    pub type_exports: Vec<ExportedType>,
    /// exported GENERIC fns (the linkable-classes phase): names +
    /// placeholder signatures — the bodies ride the owner-side request
    /// machinery
    pub fn_generics: Vec<ExportedGenericFn>,
    /// declared trait declarations (non-generic)
    pub ifaces: Vec<ExportedIface>,
    /// inherent-method rows (the linkable-classes phase): one row
    /// per struct with methods — populated since the phase that retired
    /// source-inlining
    pub inherents: Vec<ExportedInherent>,
}

/// The integer primitives' numeric-method lowering table: `(receiver
/// prim, method name, intrinsic)` — one row per (prim × op). The
/// members are declared on the integer `primitive` bodies in
/// `rut/builtin/src/primitives.rut`; the checker validates the source
/// member set against this table and rut-compiler expands the call inline
/// off the receiver's width. AMBIENT like the primitives themselves.
pub fn prim_methods() -> Vec<(crate::types::TypeId, IdentId, crate::ops::Intrinsic)> {
    use crate::ops::Intrinsic::*;
    use crate::types::{TY_I16, TY_I32, TY_I64, TY_I8, TY_U16, TY_U32, TY_U64, TY_U8};
    const OPS: &[(IdentId, Intrinsic)] = &[
        (sym::WRAPPING_ADD, WrappingAdd),
        (sym::WRAPPING_SUB, WrappingSub),
        (sym::WRAPPING_MUL, WrappingMul),
        (sym::WRAPPING_SHL, WrappingShl),
        (sym::SATURATING_ADD, SaturatingAdd),
        (sym::SATURATING_SUB, SaturatingSub),
        (sym::SATURATING_MUL, SaturatingMul),
        (sym::CHECKED_ADD, CheckedAdd),
        (sym::CHECKED_SUB, CheckedSub),
        (sym::CHECKED_MUL, CheckedMul),
    ];
    [TY_I8, TY_I16, TY_I32, TY_I64, TY_U8, TY_U16, TY_U32, TY_U64]
        .iter()
        .flat_map(|&prim| OPS.iter().map(move |&(name, i)| (prim, name, i)))
        .collect()
}

/// The boot primitive names a `primitive <name> { .. }` item may
/// declare (the plan's prelude is exactly this set). `str`, `bytes`,
/// `opaque`, and `map` declare members; the float primitives declare
/// the float math surface (`sqrt`..`signum`, engine-executed);
/// `bool`/`nil` declare none. `map` is the one generic boot primitive
/// (two type parameters); a set is not a primitive.
pub fn is_boot_primitive(name: IdentId) -> bool {
    use crate::types::{
        TY_BOOL, TY_BYTES, TY_F32, TY_F64, TY_I16, TY_I32, TY_I64, TY_I8, TY_NIL, TY_OPAQUE,
        TY_STR, TY_U16, TY_U32, TY_U64, TY_U8,
    };
    if name == sym::MAP {
        return true;
    }
    [
        TY_NIL, TY_BOOL, TY_STR, TY_BYTES, TY_F32, TY_F64, TY_I8, TY_I16, TY_I32, TY_I64, TY_U8,
        TY_U16, TY_U32, TY_U64, TY_OPAQUE,
    ]
    .iter()
    .any(|&t| sym::primitive_name(t) == Some(name))
}

/// Is `(prim, member)` a lowered primitive member? The source
/// `primitive` bodies may declare only these; anything else is a
/// compile error (the lowering table is the law).
pub fn is_lowered_prim_member(prim: IdentId, member: IdentId) -> bool {
    if prim == sym::MAP {
        return matches!(
            member,
            m if m == sym::NEW
                || m == sym::WITH_CAPACITY
                || m == sym::PUT
                || m == sym::GET
                || m == sym::HAS
                || m == sym::REMOVE
                || m == sym::LEN
        );
    }
    if prim == sym::STR {
        return matches!(
            member,
            m if m == sym::LEN
                || m == sym::CODE_AT
                || m == sym::SLICE
                || m == sym::STARTS_WITH
                || m == sym::FROM_CODE
                || m == sym::JOIN
        );
    }
    if prim == sym::BYTES {
        return matches!(
            member,
            m if m == sym::LEN
                || m == sym::SLICE
                || m == sym::ZEROED
                || m == sym::FROM
                || m == sym::CONCAT
        );
    }
    if prim == sym::OPAQUE {
        return member == sym::DOWNCAST;
    }
    // the float primitives' member surface: the one table answers
    // both widths (`primitive f32`/`f64` declare the float math
    // members; the checker validates the bodies against this)
    if prim == sym::F32 || prim == sym::F64 {
        return float_member(prim, member).is_some();
    }
    prim_methods()
        .iter()
        .any(|(recv, n, _)| sym::primitive_name(*recv) == Some(prim) && *n == member)
}

/// The float primitives' numeric-method lowering table: `(receiver
/// prim, member) -> the per-width native`. ONE home — the checker
/// validates the `primitive f32`/`f64` bodies' declared members
/// against it (`is_lowered_prim_member`) and rut-compiler lowers the
/// receiver call off it. AMBIENT like the primitives themselves; the
/// width rides the answered `Nat` (the f32 slot is widened at rest).
/// The row order is the surface order: the 18 unary libm members,
/// then `pow`/`atan2`/`hypot`/`copysign`, then `fma`, then the float
/// helpers `abs`/`min`/`max`/`signum`.
pub fn float_member(prim: IdentId, member: IdentId) -> Option<crate::ops::Nat> {
    use crate::ops::Nat;
    let (f64_row, member_of) = match prim {
        p if p == sym::F64 => (true, member),
        p if p == sym::F32 => (false, member),
        _ => return None,
    };
    let nat = match member_of {
        m if m == sym::SQRT => Nat::F64Sqrt,
        m if m == sym::FLOOR => Nat::F64Floor,
        m if m == sym::CEIL => Nat::F64Ceil,
        m if m == sym::ROUND => Nat::F64Round,
        m if m == sym::TRUNC => Nat::F64Trunc,
        m if m == sym::EXP => Nat::F64Exp,
        m if m == sym::LN => Nat::F64Ln,
        m if m == sym::LOG2 => Nat::F64Log2,
        m if m == sym::LOG10 => Nat::F64Log10,
        m if m == sym::SIN => Nat::F64Sin,
        m if m == sym::COS => Nat::F64Cos,
        m if m == sym::TAN => Nat::F64Tan,
        m if m == sym::ASIN => Nat::F64Asin,
        m if m == sym::ACOS => Nat::F64Acos,
        m if m == sym::ATAN => Nat::F64Atan,
        m if m == sym::SINH => Nat::F64Sinh,
        m if m == sym::COSH => Nat::F64Cosh,
        m if m == sym::TANH => Nat::F64Tanh,
        m if m == sym::POW => Nat::F64Pow,
        m if m == sym::ATAN2 => Nat::F64Atan2,
        m if m == sym::HYPOT => Nat::F64Hypot,
        m if m == sym::COPYSIGN => Nat::F64Copysign,
        m if m == sym::FMA => Nat::F64Fma,
        m if m == sym::ABS => Nat::F64Abs,
        m if m == sym::MIN => Nat::F64Min,
        m if m == sym::MAX => Nat::F64Max,
        m if m == sym::SIGNUM => Nat::F64Signum,
        _ => return None,
    };
    Some(match (f64_row, nat) {
        // the f32 twin is the same member one block down (the enum's
        // two 27-variant blocks answer each other 1:1)
        (false, n) => match n {
            Nat::F64Sqrt => Nat::F32Sqrt,
            Nat::F64Floor => Nat::F32Floor,
            Nat::F64Ceil => Nat::F32Ceil,
            Nat::F64Round => Nat::F32Round,
            Nat::F64Trunc => Nat::F32Trunc,
            Nat::F64Exp => Nat::F32Exp,
            Nat::F64Ln => Nat::F32Ln,
            Nat::F64Log2 => Nat::F32Log2,
            Nat::F64Log10 => Nat::F32Log10,
            Nat::F64Sin => Nat::F32Sin,
            Nat::F64Cos => Nat::F32Cos,
            Nat::F64Tan => Nat::F32Tan,
            Nat::F64Asin => Nat::F32Asin,
            Nat::F64Acos => Nat::F32Acos,
            Nat::F64Atan => Nat::F32Atan,
            Nat::F64Sinh => Nat::F32Sinh,
            Nat::F64Cosh => Nat::F32Cosh,
            Nat::F64Tanh => Nat::F32Tanh,
            Nat::F64Pow => Nat::F32Pow,
            Nat::F64Atan2 => Nat::F32Atan2,
            Nat::F64Hypot => Nat::F32Hypot,
            Nat::F64Copysign => Nat::F32Copysign,
            Nat::F64Fma => Nat::F32Fma,
            Nat::F64Abs => Nat::F32Abs,
            Nat::F64Min => Nat::F32Min,
            Nat::F64Max => Nat::F32Max,
            Nat::F64Signum => Nat::F32Signum,
            _ => unreachable!("float_member: non-float row"),
        },
        (true, n) => n,
    })
}

/// The argument tail a float member takes (the receiver excluded):
/// the unary libm members and the helpers take none, the binary
/// members one, `fma` two. The lowering lane's arity gate reads this —
/// the signature data rides beside the table.
pub fn float_member_args(nat: crate::ops::Nat) -> u8 {
    use crate::ops::Nat;
    match nat {
        Nat::F64Fma | Nat::F32Fma => 2,
        Nat::F64Pow
        | Nat::F32Pow
        | Nat::F64Atan2
        | Nat::F32Atan2
        | Nat::F64Hypot
        | Nat::F32Hypot
        | Nat::F64Copysign
        | Nat::F32Copysign
        | Nat::F64Min
        | Nat::F32Min
        | Nat::F64Max
        | Nat::F32Max => 1,
        _ => 0,
    }
}

// ---- the owner-anchored instantiation ledger ----
//
// Instantiation is owned by the declaring package: `Vec<i64>` is ONE row
// program-wide, wherever the bodies were compiled. Every program carries
// the canonical identity of the instantiations it holds — `(owner, decl,
// args)` — and link unifies rows sharing a key: the first module in link
// order claims the type row (and the instantiation's functions); later
// mirrors redirect onto the claim. This is the trait table's merge-by-name
// law, generalized to monomorphizations. Keys cross binaries (the rows
// ride the wire), so a consumer compiled against a packaged binary
// resolves its requests against the instantiations the pack baked in.

/// One instantiation's type row: the declaring package (`owner`, an
/// interned pkg spec), the declared struct/struct name, the concrete type
/// arguments, and the program-local row the instantiation interned into.
/// `args` are `TypeId`s into this program's table — foreign arguments
/// keep their declaring scope (`pack(scope, local)`), which is what makes
/// the key comparable across programs (both sides spell the requester's
/// block the same way).
#[derive(Clone, Debug, PartialEq)]
pub struct InstTy {
    pub owner: IdentId,
    pub decl: IdentId,
    pub args: Vec<TypeId>,
    pub ty: TypeId,
}

/// One instantiation fn identity: which member of which owner-anchored
/// shape this compiled function instantiates. `subst`/`origins` carry the
/// completed substitution's VALUES in declaration order (the parameter
/// names are positional, never part of the key). `Lambda`/`ForOfEmit`
/// instantiations are absent — they are unit-local by construction and
/// never referenced across packages.
#[derive(Clone, Debug, PartialEq)]
pub enum InstFnKind {
    Free {
        name: IdentId,
        subst: Vec<TypeId>,
        origins: Vec<TypeId>,
    },
    Method {
        data: IdentId,
        name: IdentId,
        subst: Vec<TypeId>,
        origins: Vec<TypeId>,
    },
    HostThunk {
        name: IdentId,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct InstFn {
    pub owner: IdentId,
    pub kind: InstFnKind,
    /// this program's local fn id for the instantiation
    pub fid: u32,
}

#[derive(Clone, Debug, Default)]
pub struct Program {
    pub name: String,
    /// the module's stable scope; `0` if unset
    pub scope: crate::id::ScopeId,
    /// the name context for every [`IdentId`] in this program — type
    /// names, field names, trait/method names, function names, entry
    /// points, and the in-memory [`ModuleExports`]. Self-contained: a
    /// decoded program rebuilds it from the binary's name table.
    pub interner: Interner,
    /// the module's exports, for using modules — on the wire since v16
    /// (names are ids into this program's interner, and a decoded
    /// `ModuleExports` shares the rebuilt table). A `Program` is one
    /// compiled unit and these are that unit's exports; the linked
    /// program carries the merged exports of every unit (`link.rs`).
    pub exports: ModuleExports,
    pub types: TypeTable,
    pub ifaces: Vec<IfaceDesc>,
    /// global trait-method slots: (trait id, method index)
    pub iface_slots: Vec<(u32, u32)>,
    /// the declared-conformance pairs: (type, interface instantiation),
    /// sorted. A type implements an interface only by being in this table.
    pub type_impls: Vec<(TypeId, u32)>,
    /// per-type vtables: entry per type, mapping slot → func id
    pub vtables: Vec<Vec<Option<u32>>>,
    /// per-type disposal rows: entry per type, `Some(dispose func id)`
    /// when the type implements `Disposal` — the release path's table
    /// (the engine calls `dispose` at refcount zero; never a vtable
    /// slot). Module-local ids pre-link, global after.
    pub disposal_impls: Vec<Option<u32>>,
    pub consts: Vec<ConstVal>,
    pub funcs: Vec<FuncCode>,
    /// the entry points: the `entry fn`s, as `(name, fn id)` — the
    /// names the host calls by string. Entry points face the host;
    /// `exports` face using modules.
    pub entry_points: Vec<(IdentId, u32)>,
    /// the owner-anchored instantiation ledger (see [`InstTy`])
    pub inst_types: Vec<InstTy>,
    /// the owner-anchored instantiation fn ledger (see [`InstFn`])
    pub inst_fns: Vec<InstFn>,
    /// the generic-body templates (v22): placeholder compilations of
    /// every exported generic decl, appended after `funcs` — the index
    /// the link lane monomorphizes from (see [`TemplateRow`]). Empty on
    /// the linked program: templates serve the pre-link owner mount.
    pub templates: Vec<TemplateRow>,
    /// the template window's bound-member stubs (see [`TemplateStub`])
    pub template_stubs: Vec<TemplateStub>,
    /// the first fid of the template window (v22): every func at or
    /// above it is template-derived (an exported template, a nested
    /// instantiation the template pass cascaded to, or a lambda minted
    /// inside one) — the link lane's materialization rematerializes
    /// each against the request's arguments. `funcs.len()` when the
    /// module ships no templates.
    pub template_first_fid: u32,
    /// the template window's END (exclusive): the func count the binary
    /// decoded with. Bodies the link lane materializes append BEYOND it
    /// — they are real instantiations, not window entries — so link's
    /// window drop stops here. `funcs.len()` on a fresh compile.
    pub template_end_fid: u32,
}

impl Program {
    /// The text of an interned name in this program.
    pub fn name_of(&self, id: IdentId) -> &str {
        self.interner.name(id)
    }

    /// A type's name — the display form of [`RutType::name`](crate::types::RutType).
    pub fn type_name(&self, id: TypeId) -> &str {
        self.interner.name(self.types.type_at(id).name)
    }

    /// A function's name.
    pub fn func_name(&self, f: &FuncCode) -> &str {
        self.interner.name(f.name)
    }

    /// The function an entry-point name binds, if any. Linear over the
    /// (few) entry points — the host calls by string, the table stores
    /// ids.
    pub fn entry_point(&self, name: &str) -> Option<u32> {
        self.entry_points
            .iter()
            .find(|(n, _)| self.interner.name(*n) == name)
            .map(|(_, f)| *f)
    }
    pub fn slot_of(&self, iface_id: u32, method: u32) -> Option<u32> {
        self.iface_slots
            .iter()
            .position(|&(t, m)| t == iface_id && m == method)
            .map(|i| i as u32)
    }
}

// ---- encoding ----

/// `RUTC` — the compiler/VM value wire (and the wasm handoff), never a
/// file artifact.
pub const MAGIC: &[u8; 4] = b"RUTC";
/// v6: the primitive-optional element store (`[?prim]` arrays hold raw
/// payloads + nil tags) — array element ops bake the new
/// `OptPrim`/`OptPrimRaw`/`OptPrimLoad` repr codes; stale v5 artifacts carry
/// Ref-repr element ops the new engines must not run on raw stores, and are
/// rejected with the standard version error
/// v7: `opaque.downcast<T>(o)` yields `?T` (refval-round2) — a declared-
/// surface change (the 5→6 precedent): stale v6 artifacts carry the tuple
/// shape's `(T, bool)` lowering and are rejected with the standard version
/// error
/// v8: the StackTrace surface — the
/// the intrinsic surface: `StackTrace::capture` + the struct
/// (the member contract), a declared-surface change (the 6→7
/// precedent); the func table also serializes `pos` (pc → line/col)
/// beside `spans`, so stale v7 artifacts are rejected with the standard
/// version error
/// v8 (still): the entry-err contract (err-channel phase 3) rides 8 —
/// `entry fn` returns widened to `(?T, err)` under the ORIGINAL rule,
/// which is a CHECK relaxation, not a format change: no new op, no new
/// type encoding (`Opt` already serializes), no declared-surface change.
/// Old artifacts are bit-identical in behavior (their root ret types can
/// never mention `Opt` — the old checker rejected exactly that), and the
/// reverse direction is toolchain-guarded (an old compiler refuses the
/// source, so it can never emit such an artifact). The 6→7 and 7→8 bumps
/// were both format-affecting; this is not, and a bump would burn every
/// cached v8 artifact for zero protection.
/// v9: the orphan rule — a
/// REJECTION addition, the 5→6 precedent: a source whose `impl Trait for
/// Type` names a trait and a type both defined outside its pkg compiles
/// under 8 and is refused under 9. Codegen is invariant (the rule gates
/// which sources reach emit, never what emit produces — dispatch,
/// vtables and byte output are identical), so no decode/verify change
/// rides this: the bump is policy, not format necessity, and a v8
/// artifact remains behaviorally correct forever. It moves because the
/// version byte is the only provenance marker the wire carries
/// about the law that produced it — rejecting-more can strand a source,
/// and the byte is what says which law it was.
/// v11: the opaque-is law (opaque-is batch phase 1) — `is` on an
/// opaque box answers BY THE BOX: `o is X` misses for every payload X
/// (concrete AND trait — the IsType/IsIface op bodies read `cell.ty`),
/// `o is opaque` (or an alias) stays true, and `downcast<T>` is the
/// only recovery (its TidOf keeps reading the payload — the ONE
/// legitimate see-through). A POLICY bump per the v9 precedent: no new
/// op, no new type encoding, no declared-surface row — the op stream
/// is byte-identical before/after — but old artifacts are NOT
/// behavior-identical (the same `istype` bytes answer differently
/// under the new engine), so the v8 no-bump shield fails and the byte
/// is what says which `is` law an artifact's answers belong to. The
/// bump's cost is refusing pre-packed v10 wire artifacts — forcing a
/// re-pack under the law their bytes will actually run with.
/// v10: the general scan/classify + builder surface (json-perf batch
/// phase 2) — new opcode-stream encodings (the `StrScan`/`StrStartsWith`
/// natives and the `StrBuf` builder's five), a new boot type (`StrBuf`,
/// type id 17, kind tag 15) and a new declared-surface row
/// (`NativeTy::StrBuf`) — the 7→8 precedent: a v9 engine rejects every
/// v10 artifact's new nats/kinds with the standard version error, so
/// stale artifacts must be refused, not misread.
/// v12: the char exorcism (nmap-hostvals batch phase 1) — the
/// enumerated `char` finishes dying and the wire moves with it: the
/// char prim tag (11) is WITHDRAWN from `PrimTy` (opcode 47 `Conv`'s
/// from/to operand bytes never carry it again — every codepoint now
/// rides a plain u32), const tag 3 (`ConstVal::Char`, decode-only dead
/// since the literal removal) is withdrawn, and opcode 48 (`StrCharAt`,
/// the char-register op) is REPLACED by `StrCodeAt` (91) — the op at
/// 48 is retired, NEVER re-meaninged: an old artifact fails at the
/// version byte first, and one that forced past it still fails loudly
/// (`bad opcode 48`). The new `Nat::StrFromCode` (21) and the reserved
/// `TY_CHAR` boot row (a `Nil` shell holding the wire-stable ids fixed)
/// ride the same bump. Old v11 artifacts are refused — none may be
/// misread under the new law.
/// v14: the disposal surface — a new boot type (`DisposalContext`,
/// type id 22, kind tag 17) and new declared-surface rows
/// (`NativeTy::DisposalContext`) — the v10
/// precedent: an artifact compiled here may reference the new boot id
/// or kind, which an older engine can neither place in its boot table
/// nor decode, so stale artifacts are refused at the version byte
/// instead of misread.
/// v15: the disposal dispatch — the binary gains a per-type `dispose`
/// section beside the vtables (entries as `(ty, func)`, one row per
/// type implementing `Disposal`). The v14 interim carried the surface
/// decl-only and had no such section, so a stale v14 artifact would
/// misparse the func table as disposal rows — refused at the version
/// byte, the v10 precedent again.
/// v16: exports on the wire — a declared-surface change. The encoded
/// program now carries its full exports after the main
/// tables: the namespace head, exported fns (with their async/host
/// rows), consts, the carried type descriptors + scope blocks + type
/// exports, trait decls, impl registrations (both ABI lists), the
/// native rows with their ambient bits — plus a reserved
/// length-prefixed inherent-impl table (zero rows, populated by the
/// linkable-classes phase within the same format version). A consumer
/// can no longer rebuild the exports
/// from `.d.rut` text (impl→fn-local ids, trait-table indices,
/// namespace/host rows are not derivable without guesswork), so stale
/// v15 artifacts — which carry no exports section — are refused with
/// the standard version error.
/// v20: the `builtin trait` row kind is GONE — the select + type-surface
/// plan's lanes 3+4. `Future<T>` and `RunContext` became CLOSED builtin
/// structs (native type tags 5/6; `TyKind::Future { elem }` kind tag 18 —
/// the async handle, engine-minted only), `Iterable`/`Disposal` became
/// the bracket markers, and the engine-trait export rows left
/// `ModuleExports::core`. The inherent-method rows gained the
/// designated-slot marker byte (`ExportedMethod::marker`), so a stale
/// v19 artifact misparses the first marked method row — refused with
/// the standard version error, the v15 precedent.
/// v17: owner-anchored instantiation — a declared-surface change.
/// Type exports gain their generic parameter lists, and the program
/// carries its instantiation ledger (type rows + fn identities, each
/// keyed by `(owner pkg, decl, arguments)`), so link unifies rows
/// sharing a key into ONE program-wide instantiation and a consumer
/// can resolve its requests against a packaged binary's ledger.
/// Stale v16 artifacts carry neither — refused with the standard
/// version error. The v17 exports also POPULATED the inherent-impl
/// table v16 reserved (the reservation paid off — that half of the
/// linkable-classes phase rode without a bump).
/// v18: the linkable-classes phase, declared-surface half — the
/// exports gain their exported GENERIC fns (`decode_json<T>` and
/// friends: name + parameter names + the `#<param>`-spelled
/// signature). A generic fn's body exists per argument list, so the
/// consumer mints the mirror instantiation and requests the body from
/// the owner; the signature is what the call site typechecks against.
/// Stale v17 artifacts carry no fn-generics section — refused with the
/// standard version error.
/// v19: the builder leaves the engine (the host strbuild pkg) — the
/// `TyKind::StrBuf` kind (tag 15) and `NativeTy::StrBuf` (tag 2) are
/// WITHDRAWN, never re-meaninged, and the five `Nat::StrBuf*` rows
/// (16–20) die with them — every later nat's tag shifts down (the
/// tags are positional). An artifact compiled under v18 or earlier
/// carries the withdrawn kind, the withdrawn native row, or the
/// shifted nat tags, so stale artifacts are refused at the version
/// byte, the v12 precedent.
/// v21: the structural-interfaces fork (the select + type-surface plan's
/// lane 6). `trait` and `impl I for T` are GONE — at this fork observed
/// capability rode the member set, so the exports' impl-registration
/// rows (`ExportedImpl`), the native-iface table (`NativeTrait`, already
/// empty since v20), and the `ImplMethod` instantiation-ledger tag (2)
/// all leave the wire. Interfaces themselves cross exactly as traits
/// did (`ExportedIface`, the same layout — renamed, not re-shaped), the
/// vtable + `CallI` slot dispatch is unchanged, and `IsTrait` keeps its
/// opcode/tag as the capability probe under its new name `IsIface`.
/// (v29 supersedes the member-shape half: conformance is declared, a
/// type's head names its interfaces.)
/// Old v20 artifacts are refused at the version byte.
/// v22: generic bodies ride the binary — the templates section. After
/// the exports, the wire carries the template index (first fid, then
/// one row per exported generic decl: kind tag, name(s), the
/// `#<param>` placeholder rows, the bound names, the body's fid, and
/// the row's bound-member stubs) — the bodies themselves are ordinary
/// funcs inside the template window. A consumer-spelled shape
/// monomorphizes at link from these rows; NO source rides the binary
/// anymore (v21's generic-source riding is dead — its artifacts are
/// v21 binaries, refused here). Stale v21 artifacts refuse with the
/// standard version error; the recipe is re-pack + re-tag + `rut
/// install` re-pin (old CDN pins die at this gate, by law).
/// v23: the legacy-tables cut — the retired `WELL_KNOWN` rows and the
/// reserved boot shells are removed and the symbol/boot ids renumbered
/// dense; the exports section drops the retired namespace head's filler
/// byte. Every earlier artifact refuses at this byte.
/// v24: the field dial crosses units — every `Data` row's fields gain
/// one vis tag byte (the member-visibility dial: pub / pub(pkg) /
/// pub(super) / private; the member-vis field plan's Act 1). The used
/// module's export rows now answer the `.field` gate for a record this unit
/// holds no decl for, closing the cross-package field gap. Stale v23
/// artifacts misparse the first tagged field row — refused with the
/// standard version error; the recipe is re-pack + re-tag + `rut
/// install` re-pin.
/// v25: the poison type's boot row (the tykind-err lane) — `TyKind::Err`
/// at boot id 20 (kind tag 19). The boot prefix rides the wire, so the
/// extra row shifts every non-boot dense id: a v24 artifact's type table
/// misaligns under the new boot line — refused with the standard version
/// error; the recipe is re-pack + re-tag + `rut install` re-pin.
/// v26: one block per scope — a scope's type block registers ONCE in a
/// table (`TypeTable::use_block` no longer appends a later export
/// record's re-shipped copy of an already-registered scope). Exports
/// built under the fix carry one copy of every carried block, so a
/// consumer may read each block as running from its base to the next
/// base. A v25 export record still carries the stale copies BETWEEN two
/// live bases; the
/// consumer attributes them to the scope below, a structural spelling
/// (`intern`) then leaves the table through the wrong scope, and the VM
/// dies at boot on an out-of-range type id. Refused with the standard
/// version error; the recipe is re-pack the directory.
/// v27: a re-export is an export row — the exports section's fn rows
/// gain a declaring-unit scope tag, and its type and generic-fn rows
/// gain an owner tag (the `pub use` re-export's DECLARING package). A
/// v26 export record
/// has neither tag; the decoder would read the next row's bytes as the
/// tag, misparse the section, and bind a re-exported name to whatever id
/// happens to sit there. Refused with the standard version error; the
/// recipe is re-pack the directory.
/// v28: the ambient-vocabulary flip — core's callable surface goes
/// import-gated. THREE wire-visible changes in one bump: (1) the
/// retired natives leave the `Nat` enum MID-RUN — `Nat::BytesClone`
/// (the `b.clone()` member) at tag 7 and `Nat::StrScan` (the fused
/// json tokenizer scan) at tag 14 are WITHDRAWN, never re-meaninged,
/// and every later nat's tag shifts down (the tags are positional, the
/// v19 shift law). (2) `StrStartsWith`'s argv arity changes 2→1 — the
/// `from` parameter retired with the `scan` member (offset cases spell
/// `slice(pos, len)`); an old artifact's 2-arg call misreads the new
/// native's arguments. (3) the codec vocabulary crosses: new
/// `Op::DecodeUtf8 { dst, src, ty }` opcode (the strict decode — the op
/// carries its tuple type, the MakeOpt law) and the `DecodeUtf8Lossy`
/// nat. The AMBIENT BITS themselves are data the exports section
/// carries, but the flip is a LAW, not a format: the declared-surface
/// rows change which names bind use-less, and only this engine's law
/// says how. Retired members (`str.code`/`scan`/`encode`,
/// `bytes.decode`/`clone`) diagnose as ordinary member misses in
/// either engine — but stale artifacts run under the WRONG surface
/// law, so they refuse at this byte. Every compiled artifact re-packs
/// ("stale bytes re-pack, they never load back"); std zips are source,
/// they just re-compile.
/// v29 carries THREE laws at once. (1) the one-sequence law — `[T]`
/// grows in place. Two new natives, `Nat::ArrPush` (tag 17) and
/// `Nat::ArrPop` (tag 18), appended after `DecodeUtf8Lossy` (nat tags
/// are positional, the v19 shift law). A v28 artifact carries no
/// push/pop call and remains behavior-identical for its own op stream,
/// but the engine's sequence law changed (a `[T]` is growable,
/// `push`/`pop` are its members) and the byte is what says which law
/// an artifact's bytes belong to; every compiled artifact re-packs at
/// its source. (2) the map kind — `TyKind` gains `Map { key, val }` at
/// kind tag 20 (the keyed table `map<K, V>`). No old artifact decodes:
/// VERSION is the only gate, and the new tag is unreachable in a v28
/// stream (the old codec answered "bad type kind tag 20"). There is no
/// `Set` kind — a set is `map<K, nil>`. (3) the declared-conformance
/// law — a type implements an interface only by naming it on its own
/// head. Every exported type row carries its crossable declared impl
/// rows (`ExportedType::impls`), so a consumer reads the declaration
/// instead of re-discovering the member set; `IfaceMethod` carries the
/// member's receiver/async flags, so a cross-package declaration is
/// checkable without the interface's AST; and the linked program
/// carries its `type_impls` declaration pairs — the runtime `is`
/// truth. A v28 artifact carries none of these (its type export rows
/// end at the owner tag, its iface methods end at `ret`, and the
/// program has no pair table), so it would misparse the section and
/// bind conformance by shape. Refused with the standard version error;
/// the recipe is re-pack + re-tag + `rut install` re-pin.
/// v30: the one-record law — the type export row drops its `is_class`
/// byte (one record form; the field `FieldVis` rows are the whole
/// literal gate now), so a v29 export row would shift every following
/// byte by one. Stale bytes re-pack ("stale bytes re-pack, they never
/// load back"); std zips are source, they just re-compile.
/// v31: the marker cut — the `[iterable]` and `[constructor]` bracket
/// markers are GONE (the designated-member law they rode is superseded:
/// `for..of` takes a sequence only, and a struct's call form is the
/// newtype mint — `[disposal]` is the one marker left). The wire's
/// marker byte keeps its shape but its closed set is {0 none,
/// 1 `[disposal]`}: the v20 codes 2/3 are WITHDRAWN, never re-meaninged,
/// and the retired marker words leave `WELL_KNOWN` (the survivors
/// renumbered dense, the v23 precedent). A v30 artifact compiled from
/// a marked member carries a withdrawn code — refused at this byte;
/// the recipe is re-pack + re-tag + `rut install` re-pin.
/// v32: the type question's one spelling — the `type_id<T>()`
/// pseudo-call and the `is` keyword died. Their well-known rows left
/// the table (`typeid`/`typeof` appended at the end), so every
/// instance-local name id in a v31 artifact would decode one row
/// early; and the two probe opcodes are WITHDRAWN (the old 39
/// `IsType` / 40 `IsIface` tags answer `bad opcode` now, never
/// re-meaninged — the v12 precedent), so a v31 artifact's probe ops
/// refuse at decode instead of answering by a law their producer
/// never wrote. The type question's three homes are `typeid T ==
/// typeid U` (static), `opaque::downcast<T>` (erased), and the
/// reflection door (the core-reflect plan's). Refused with the
/// standard version error at the gate; the recipe is re-pack +
/// re-tag + `rut install` re-pin.
/// v33: the one-construction law — the type export row drops its
/// `newtype` byte (the positional one-field decl is gone: one shape
/// grammar, the braced field list, and no compiler-provided call
/// form — construction is a struct method or a record literal). A
/// v32 export row would shift every following byte by one. Stale
/// bytes re-pack ("stale bytes re-pack, they never load back"); std
/// zips are source, they just re-compile.
/// v34: the const field law's wire byte — each `Data` field row gains
/// one byte after the vis byte (a v33 row shifts every following
/// byte). Stale bytes re-pack ("stale bytes re-pack, they never load
/// back"); std zips are source, they just re-compile.
/// v35: the float math law — the float primitives' own ambient member
/// surface. TWO vocabulary movements at once. (1) the 54 float
/// `Nat` rows append at the enum's tail (tags 26..79, the v19
/// positional law — compatible alone). (2) the 27 member names
/// (`sqrt`..`signum`) append at `WELL_KNOWN`'s tail — and THAT is
/// the bump: the name table serializes only the instance-local tail
/// with the well-known range implied by the format, so the append
/// re-bases every local id an old artifact carries and the artifact
/// would decode one name early everywhere. Refused with the standard
/// version error; the recipe is re-pack + re-tag + `rut install`
/// re-pin ("stale bytes re-pack, they never load back"); std zips
/// are source, they just re-compile.
/// v36: the one-signature law — the wire carries ONE signature shape.
/// `params[0]` is the receiver: every signature table (`IfaceMethod`,
/// `FuncCode`, `ExportedMethod`) now spells the receiver as its first
/// parameter where the member bears `self`, and the three redundant
/// flag bytes (`IfaceMethod.has_self`, `FuncCode.is_method`,
/// `ExportedMethod.has_self`) leave the wire — no second encoding. The
/// `CallM` opcode (tag 16) is WITHDRAWN with them (`Call` is the one
/// direct call; the old tag answers `bad opcode` now, never
/// re-meaninged — the v32 probe precedent): `a.x(y)` and `A::x(a, y)`
/// lower to the same `Call`, the receiver `argv[0]`. A v35 artifact's
/// signatures exclude the receiver, so every method signature would
/// decode one parameter short. Refused with the standard version
/// error; the recipe is re-pack + re-tag + `rut install` re-pin; std
/// zips are source, they just re-compile.
/// v37: the vocabulary amendment v3 — the raw type-id word is
/// `__builtin_typeof` (the `typeid` spelling died), the type-position
/// `typeof` lane is gone, and `core::ty::is_same_type` joins as the
/// ungated static question. The WELL_KNOWN rows `typeid`/`typeof`
/// left the table and the survivors renumbered dense (the v32
/// deletion precedent): a v36 artifact's float-member ids (97..)
/// would decode two rows off, so every stale artifact refuses with
/// the standard version error; the recipe is re-pack + re-tag +
/// `rut install` re-pin; std zips are source, they just re-compile.
/// v38: the manifest gate's origin marker — the three re-export row
/// kinds (`ExportedFn`, `ExportedGenericFn`, `ExportedType`) gain one
/// bool after their last field (`gated_origin`: the row's origin is
/// the declaring pkg's manifest-gated surface, `core::reflect` — the
/// importing unit binds it only when its OWN manifest declares the
/// capability). A v37 artifact's rows decode without the bit, so
/// every stale artifact refuses with the standard version error; the
/// recipe is re-pack + re-tag + `rut install` re-pin; std zips are
/// source, they just re-compile.
/// `RUTC` is the compiler/VM value wire and the wasm handoff — never a
/// file artifact and never a `.rutbundle` member.
/// v39: the export-row linkage byte — each `ExportedFn` row gains one
/// linkage byte at its tail (after `gated_origin`), and each
/// `ExportedType` row gains one before its `impls` count.
/// A v38 row would decode the byte as the next row's first byte,
/// so every stale artifact refuses with the standard version error;
/// the recipe is re-pack + re-tag + `rut install` re-pin; std zips
/// are source, they just re-compile.
/// v40: the kind law — `TyKind` gains `AsyncFrame { fields, host }` at
/// kind tag 21 (`u8(21); u8(host); u32(fields.len()); <tag-8 field
/// bytes>`) and `Data` is renamed `Struct` (tag 8, byte-for-byte). The
/// frame family is the row's KIND, never its name's prefix. A v39
/// stream never carries tag 21 (the old codec answered "bad type kind
/// tag 21"), but the kind rename moves no bytes — the bump is the
/// discipline line every vocabulary movement takes. Refused with the
/// standard version error; the recipe is re-pack + re-tag +
/// `rut install` re-pin; std zips are source, they just re-compile.
pub const VERSION: u32 = 40;

pub fn encode(prog: &Program) -> Vec<u8> {
    let mut e = Enc::default();
    e.bytes(MAGIC);
    e.u32(VERSION);
    e.str(&prog.name);

    // the name table: only the instance-local tail of the interner — the
    // well-known range is implied by the format itself
    let wk = prog.interner.well_known_len() as usize;
    let tail = &prog.interner.names()[wk..];
    e.u32(tail.len() as u32);
    for n in tail {
        e.str(n);
    }

    // types
    e.u32(prog.types.types.len() as u32);
    for t in &prog.types.types {
        e.u32(t.name.0);
        encode_kind(&mut e, &t.kind);
    }
    // ifaces
    e.u32(prog.ifaces.len() as u32);
    for t in &prog.ifaces {
        e.u32(t.name.0);
        e.u32(t.methods.len() as u32);
        for m in &t.methods {
            e.u32(m.name.0);
            e.tys(&m.params);
            e.u32(m.ret);
            e.u8(m.is_async as u8);
        }
    }
    // trait slots
    e.u32(prog.iface_slots.len() as u32);
    for &(t, m) in &prog.iface_slots {
        e.u32(t);
        e.u32(m);
    }
    // declared-conformance pairs (v29): (type, interface instantiation)
    e.u32(prog.type_impls.len() as u32);
    for &(ty, iface) in &prog.type_impls {
        e.u32(ty);
        e.u32(iface);
    }
    // vtables: entries as (ty, [(slot, func)])
    let vt_entries: Vec<(u32, Vec<(u32, u32)>)> = prog
        .vtables
        .iter()
        .enumerate()
        .filter(|(_, vt)| vt.iter().any(|f| f.is_some()))
        .map(|(ty, vt)| {
            (
                ty as u32,
                vt.iter()
                    .enumerate()
                    .filter_map(|(s, f)| f.map(|f| (s as u32, f)))
                    .collect(),
            )
        })
        .collect();
    e.u32(vt_entries.len() as u32);
    for (ty, slots) in &vt_entries {
        e.u32(*ty);
        e.u32(slots.len() as u32);
        for (s, f) in slots {
            e.u32(*s);
            e.u32(*f);
        }
    }
    // disposal rows: entries as (ty, func) — the None majority is
    // implied (the decode rebuilds it)
    let disp_entries: Vec<(u32, u32)> = prog
        .disposal_impls
        .iter()
        .enumerate()
        .filter_map(|(ty, f)| f.map(|f| (ty as u32, f)))
        .collect();
    e.u32(disp_entries.len() as u32);
    for (ty, f) in &disp_entries {
        e.u32(*ty);
        e.u32(*f);
    }
    // consts
    e.u32(prog.consts.len() as u32);
    for c in &prog.consts {
        match c {
            ConstVal::I64(v) => {
                e.u8(0);
                e.i64(*v);
            }
            ConstVal::F64(v) => {
                e.u8(1);
                e.f64(*v);
            }
            ConstVal::Bool(v) => {
                e.u8(2);
                e.u8(*v as u8);
            }
            ConstVal::Str(s) => {
                e.u8(4);
                e.str(s);
            }
            ConstVal::TypeId(t) => {
                e.u8(5);
                e.u32(*t);
            }
        }
    }
    // funcs
    e.u32(prog.funcs.len() as u32);
    for f in &prog.funcs {
        e.u32(f.name.0);
        e.tys(&f.params);
        e.u32(f.ret);
        e.u32(f.n_captures);
        e.tys(&f.regs);
        e.u16s(&f.argv);
        e.u32s(&f.labels);
        e.u32(f.code.len() as u32);
        for op in &f.code {
            encode_op(&mut e, op);
        }
        e.u32(f.spans.len() as u32);
        for (pc, lo) in &f.spans {
            e.u32(*pc);
            e.u32(*lo);
        }
        for (line, col) in &f.pos {
            e.u32(*line);
            e.u32(*col);
        }
        e.u8(f.host_id.is_some() as u8);
        if let Some(h) = f.host_id {
            e.u32(h.0);
        }
    }
    // exports
    e.u32(prog.entry_points.len() as u32);
    for (n, f) in &prog.entry_points {
        e.u32(n.0);
        e.u32(*f);
    }
    // the instantiation ledger (v17): the owner-anchored identity of
    // every instantiation this program compiled — type rows first, then
    // fn identities. Names are interner ids (the tail is serialized
    // above); type ids are this program's packed ids, shared scope
    // semantics with every other table.
    e.u32(prog.inst_types.len() as u32);
    for r in &prog.inst_types {
        e.u32(r.owner.0);
        e.u32(r.decl.0);
        e.tys(&r.args);
        e.u32(r.ty);
    }
    e.u32(prog.inst_fns.len() as u32);
    for r in &prog.inst_fns {
        e.u32(r.owner.0);
        e.u32(r.fid);
        match &r.kind {
            InstFnKind::Free {
                name,
                subst,
                origins,
            } => {
                e.u8(0);
                e.u32(name.0);
                e.tys(subst);
                e.tys(origins);
            }
            InstFnKind::Method {
                data,
                name,
                subst,
                origins,
            } => {
                e.u8(1);
                e.u32(data.0);
                e.u32(name.0);
                e.tys(subst);
                e.tys(origins);
            }
            InstFnKind::HostThunk { name } => {
                e.u8(3);
                e.u32(name.0);
            }
        }
    }
    // the exports (v16): the module's export record. Names are ids into
    // the program interner — its instance-local tail is already
    // serialized above, so a decoded record shares the rebuilt table
    // (the compiler mounts a clone of it, `ModuleExports::names`). Decode
    // validates every row against the tables above it.
    encode_exports(&mut e, &prog.exports);
    // the templates section (v22): the template window's first fid, the
    // window's END (exclusive), then one index row per exported generic
    // decl — the bodies ride `funcs` (every fid in [first, end) is
    // template-derived). The end is WIRE, not implicit: a pack walk
    // that materializes consumer-served instantiations into a decoded
    // dep appends them AFTER the window (they are real ledger
    // instantiations, not window entries), so funcs.len() would
    // overstate the window and the consumer's link would drop the
    // served bodies with it. A program with no templates spells the
    // window as empty regardless of the fields (hand-built programs:
    // the decode-side law is "no templates, no window").
    let first = if prog.templates.is_empty() {
        prog.funcs.len() as u32
    } else {
        prog.template_first_fid
    };
    let end = if prog.templates.is_empty() {
        prog.funcs.len() as u32
    } else {
        prog.template_end_fid
    };
    e.u32(first);
    e.u32(end);
    e.u32(prog.templates.len() as u32);
    for t in &prog.templates {
        match &t.kind {
            TemplateKind::Free { name } => {
                e.u8(0);
                e.u32(name.0);
            }
            TemplateKind::Method { data, name } => {
                e.u8(1);
                e.u32(data.0);
                e.u32(name.0);
            }
        }
        e.tys(&t.param_rows);
        e.u32(t.bounds.len() as u32);
        for b in &t.bounds {
            e.u32(b.0);
        }
        e.u32(t.fid);
    }
    // the window's bound-member stubs: (fid, param placeholder row,
    // member name) — the materialization's resolution table
    e.u32(prog.template_stubs.len() as u32);
    for s in &prog.template_stubs {
        e.u32(s.fid);
        e.u32(s.param);
        e.u32(s.member.0);
    }
    e.out
}

/// The exports section (v16): funcs, consts, the carried
/// type descriptors + scope blocks + type exports, fn generics,
/// trait decls, the inherent-method rows, and the native rows with
/// their ambient bits — in that wire order.
/// A module's rows spell their module path qualified (`math::sqrt`,
/// the host rows' `net::connect` convention); the root's stay bare.
/// v27: a `pub use` re-export is an export row of the re-exporter — a
/// fn row carries the DECLARING unit's scope tag, and a type or
/// generic-fn row carries the declaring package's owner tag, so a
/// consumer binds the row like any of the exporter's own exports
/// (nothing chases a path across a package boundary).
fn encode_exports(e: &mut Enc, s: &ModuleExports) {
    // funcs: the usable name, its signature, the exporter's local fn
    // id, the declaring unit's scope (v27 re-export rows), and the
    // async/host rows (decl/native modules only)
    e.u32(s.funcs.len() as u32);
    for f in &s.funcs {
        e.u32(f.name.0);
        e.tys(&f.params);
        e.u32(f.ret);
        e.u32(f.local);
        // v27: the declaring unit's scope tag
        match f.scope {
            Some(sc) => {
                e.u8(1);
                e.u16(sc);
            }
            None => e.u8(0),
        }
        e.u8(f.is_async as u8);
        match f.host {
            Some(h) => {
                e.u8(1);
                e.u32(h.0);
            }
            None => e.u8(0),
        }
        // v37: the declared type-parameter count (the compiler's own
        // lane — the argv leads with one linked type id per parameter)
        e.u32(f.type_params);
        // v38: the manifest gate's origin bit (a re-export of a gated
        // surface)
        e.u8(f.gated_origin as u8);
        // v39: the linkage byte
        e.u8(f.linkage as u8);
    }
    // consts: raw scalar payloads (`ConstRaw` materializes them)
    e.u32(s.consts.len() as u32);
    for c in &s.consts {
        e.u32(c.name.0);
        e.u32(c.ty);
        e.u64(c.bits);
    }
    // the carried non-boot type descriptors — the same kind encoding
    // as the program's own table
    e.u32(s.types.len() as u32);
    for t in &s.types {
        e.u32(t.name.0);
        encode_kind(e, &t.kind);
    }
    // scope blocks: (scope, local offset inside the descriptors above)
    e.u32(s.scope_blocks.len() as u32);
    for &(scope, off) in &s.scope_blocks {
        e.u16(scope);
        e.u32(off);
    }
    // exported (pub) type names
    e.u32(s.type_exports.len() as u32);
    for t in &s.type_exports {
        e.u32(t.name.0);
        e.u32(t.local);
        e.u8(t.is_generic as u8);
        e.u32(t.params.len() as u32);
        for p in &t.params {
            e.u32(p.0);
        }
        match t.scope {
            Some(sc) => {
                e.u8(1);
                e.u16(sc);
            }
            None => e.u8(0),
        }
        // v27: the declaring package's owner tag (generic re-export rows)
        match t.owner {
            Some(o) => {
                e.u8(1);
                e.u32(o.0);
            }
            None => e.u8(0),
        }
        // v39: the linkage byte (before the impls count)
        e.u8(t.linkage as u8);
        // v29: the head's crossable declared impl rows
        e.u32(t.impls.len() as u32);
        for imp in &t.impls {
            e.u32(*imp);
        }
        // v38: the manifest gate's origin bit (a re-export of a gated
        // surface)
        e.u8(t.gated_origin as u8);
    }
    // exported generic fns: names + placeholder signatures (the bodies
    // ride the request machinery)
    e.u32(s.fn_generics.len() as u32);
    for g in &s.fn_generics {
        e.u32(g.name.0);
        e.u32(g.params.len() as u32);
        for p in &g.params {
            e.u32(p.0);
        }
        e.tys(&g.args);
        e.u32(g.ret);
        // v27: the declaring package's owner tag (re-export rows)
        match g.owner {
            Some(o) => {
                e.u8(1);
                e.u32(o.0);
            }
            None => e.u8(0),
        }
        // v38: the manifest gate's origin bit (a re-export of a gated
        // surface)
        e.u8(g.gated_origin as u8);
    }
    // trait decls: keyed by the exporter's trait-table index
    e.u32(s.ifaces.len() as u32);
    for t in &s.ifaces {
        e.u32(t.local);
        e.u32(t.name.0);
        e.u32(t.generics as u32);
        e.u32(t.methods.len() as u32);
        for m in &t.methods {
            e.u32(m.name.0);
            e.tys(&m.params);
            e.u32(m.ret);
            e.u8(m.is_async as u8);
        }
    }
    // inherent impls (struct methods): one row per struct with methods —
    // the table v16 reserved (length-prefixed, zero rows) so this
    // population rides the same format without a second bump
    e.u32(s.inherents.len() as u32);
    for ih in &s.inherents {
        e.u32(ih.target);
        e.u32(ih.methods.len() as u32);
        for m in &ih.methods {
            e.u32(m.name.0);
            e.tys(&m.params);
            e.u32(m.ret);
            e.u32(m.local);
            // v20: the designated-slot marker rides the row
            e.u8(m.marker);
            e.u32(m.generics.len() as u32);
            for g in &m.generics {
                e.u32(g.0);
            }
        }
    }
}

fn encode_kind(e: &mut Enc, k: &TyKind) {
    match k {
        TyKind::Nil => e.u8(0),
        TyKind::Prim(p) => {
            e.u8(1);
            e.u8(match p {
                PrimTy::U8 => 0,
                PrimTy::U16 => 1,
                PrimTy::U32 => 2,
                PrimTy::U64 => 3,
                PrimTy::I8 => 4,
                PrimTy::I16 => 5,
                PrimTy::I32 => 6,
                PrimTy::I64 => 7,
                PrimTy::F32 => 8,
                PrimTy::F64 => 9,
                PrimTy::Bool => 10,
            });
        }
        TyKind::Str => e.u8(2),
        TyKind::Bytes => e.u8(12),
        TyKind::Array { elem } => {
            e.u8(4);
            e.u32(*elem);
        }
        TyKind::Map { key, val } => {
            e.u8(20);
            e.u32(*key);
            e.u32(*val);
        }
        TyKind::Enum { members } => {
            e.u8(5);
            e.u32(members.len() as u32);
            for (n, v) in members {
                e.u32(n.0);
                e.i64(*v);
            }
        }
        TyKind::Struct { fields } => {
            e.u8(8);
            e.u32(fields.len() as u32);
            for f in fields {
                e.u32(f.name.0);
                e.u32(f.ty);
                e.u8(f.vis.tag());
                e.u8(f.is_const as u8);
            }
        }
        // the async frame (tag 21): the `host` poll-lane byte, then the
        // SAME per-field bytes tag 8 spells — a frame is a record cell
        TyKind::AsyncFrame { fields, host } => {
            e.u8(21);
            e.u8(*host as u8);
            e.u32(fields.len() as u32);
            for f in fields {
                e.u32(f.name.0);
                e.u32(f.ty);
                e.u8(f.vis.tag());
                e.u8(f.is_const as u8);
            }
        }
        TyKind::IfaceObj { iface_id } => {
            e.u8(9);
            e.u32(*iface_id);
        }
        TyKind::Opaque => e.u8(10),
        TyKind::Fn { params, ret } => {
            e.u8(11);
            e.tys(params);
            e.u32(*ret);
        }
        TyKind::Opt { elem } => {
            e.u8(13);
            e.u32(*elem);
        }
        // the poison type (the tykind-err lane): a CLEAN compile never
        // mints `Err`, so this arm never fires on real artifacts — it
        // exists so the closed vocabulary encodes if a poison row ever
        // rides the wire deliberately.
        TyKind::Err => e.u8(19),
    }
}

pub fn decode(bytes: &[u8]) -> Result<Program, String> {
    let mut d = Dec { b: bytes, pos: 0 };
    let mut magic = [0u8; 4];
    d.bytes(&mut magic)?;
    if &magic != MAGIC {
        return Err("not a rut module binary (bad magic)".into());
    }
    let ver = d.u32()?;
    if ver != VERSION {
        return Err(format!(
            "unsupported module binary version {ver} — this toolchain reads {VERSION} only; re-pack the directory"
        ));
    }
    let name = d.str()?;
    // the name table: rebuild the interner — well-known range implied,
    // tail restored verbatim
    let mut interner = Interner::new();
    let nnames = d.u32()? as usize;
    for _ in 0..nnames {
        interner.intern(&d.str()?);
    }
    let interned = |d: &mut Dec| -> Result<IdentId, String> { Ok(IdentId(d.u32()?)) };
    let ntypes = d.u32()? as usize;
    let mut types = TypeTable::default();
    types.types.reserve(ntypes);
    for _ in 0..ntypes {
        let tname = interned(&mut d)?;
        let kind = decode_kind(&mut d)?;
        types.types.push(RutType { name: tname, kind });
    }
    let ntraits = d.u32()? as usize;
    let mut ifaces = Vec::with_capacity(ntraits);
    for _ in 0..ntraits {
        let tname = interned(&mut d)?;
        let nmethods = d.u32()? as usize;
        let mut methods = Vec::with_capacity(nmethods);
        for _ in 0..nmethods {
            let mname = interned(&mut d)?;
            let params = d.tys()?;
            let ret = d.u32()?;
            let is_async = d.u8()? != 0;
            methods.push(IfaceMethod {
                name: mname,
                params,
                ret,
                is_async,
            });
        }
        ifaces.push(IfaceDesc {
            name: tname,
            methods,
        });
    }
    let nslots = d.u32()? as usize;
    let mut iface_slots = Vec::with_capacity(nslots);
    for _ in 0..nslots {
        let t = d.u32()?;
        let m = d.u32()?;
        iface_slots.push((t, m));
    }
    // declared-conformance pairs (v29)
    let npairs = d.u32()? as usize;
    let mut type_impls = Vec::with_capacity(npairs);
    for _ in 0..npairs {
        let ty = d.u32()?;
        let iface = d.u32()?;
        type_impls.push((ty, iface));
    }
    let nvt = d.u32()? as usize;
    let mut vtables = vec![Vec::new(); types.types.len()];
    for _ in 0..nvt {
        let ty = d.u32()? as usize;
        let n = d.u32()? as usize;
        let mut vt = vec![None; iface_slots.len()];
        for _ in 0..n {
            let s = d.u32()? as usize;
            let f = d.u32()?;
            vt[s] = Some(f);
        }
        vtables[ty] = vt;
    }
    // disposal rows: entries as (ty, func); every unnamed type is None
    let ndisp = d.u32()? as usize;
    let mut disposal_impls = vec![None; types.types.len()];
    for _ in 0..ndisp {
        let ty = d.u32()? as usize;
        let f = d.u32()?;
        let Some(row) = disposal_impls.get_mut(ty) else {
            return Err(format!("bad disposal row (type {ty})"));
        };
        *row = Some(f);
    }
    let nconsts = d.u32()? as usize;
    let mut consts = Vec::with_capacity(nconsts);
    for _ in 0..nconsts {
        consts.push(match d.u8()? {
            0 => ConstVal::I64(d.i64()?),
            1 => ConstVal::F64(d.f64()?),
            2 => ConstVal::Bool(d.u8()? != 0),
            4 => ConstVal::Str(d.str()?),
            5 => ConstVal::TypeId(d.u32()?),
            t => return Err(format!("bad const tag {t}")),
        });
    }
    let nfuncs = d.u32()? as usize;
    let mut funcs = Vec::with_capacity(nfuncs);
    for _ in 0..nfuncs {
        let fname = interned(&mut d)?;
        let params = d.tys()?;
        let ret = d.u32()?;
        let n_captures = d.u32()?;
        let regs = d.tys()?;
        let argv = d.u16s()?;
        let labels = d.u32s()?;
        let ncode = d.u32()? as usize;
        let mut code = Vec::with_capacity(ncode);
        for oi in 0..ncode {
            match decode_op(&mut d) {
                Ok(op) => code.push(op),
                Err(e) => {
                    return Err(format!(
                        "func #{}/{} op {}/{}: {}",
                        funcs.len(),
                        nfuncs,
                        oi,
                        ncode,
                        e
                    ))
                }
            }
        }
        let nspans = d.u32()? as usize;
        let mut spans = Vec::with_capacity(nspans);
        for _ in 0..nspans {
            let pc = d.u32()?;
            let lo = d.u32()?;
            spans.push((pc, lo));
        }
        // `pos` is parallel to `spans` (v8): one (line, col) per span entry
        let mut pos = Vec::with_capacity(nspans);
        for _ in 0..nspans {
            let line = d.u32()?;
            let col = d.u32()?;
            pos.push((line, col));
        }
        let host_id = if d.u8()? != 0 {
            Some(IdentId(d.u32()?))
        } else {
            None
        };
        funcs.push(FuncCode {
            name: fname,
            params,
            ret,
            n_captures,
            regs,
            argv,
            labels,
            code,
            spans,
            pos,
            host_id,
        });
    }
    let nexp = d.u32()? as usize;
    let mut entry_points = Vec::with_capacity(nexp);
    for _ in 0..nexp {
        let n = interned(&mut d)?;
        let f = d.u32()?;
        entry_points.push((n, f));
    }
    // the instantiation ledger (v17): owner-anchored identity rows —
    // names checked against the rebuilt interner; type ids are the
    // program's packed `(scope, local)` ids, validated like every other
    // table's at mount/verify
    let nkey = d.u32()? as usize;
    let mut inst_types = Vec::with_capacity(nkey);
    for _ in 0..nkey {
        let owner = interned(&mut d)?;
        let decl = interned(&mut d)?;
        let args = d.tys()?;
        let ty = d.u32()?;
        inst_types.push(InstTy {
            owner,
            decl,
            args,
            ty,
        });
    }
    let nfnkey = d.u32()? as usize;
    let mut inst_fns = Vec::with_capacity(nfnkey);
    for _ in 0..nfnkey {
        let owner = interned(&mut d)?;
        let fid = d.u32()?;
        if fid as usize >= funcs.len() {
            return Err(format!("bad instantiation fn row (func {fid})"));
        }
        let kind = match d.u8()? {
            0 => {
                let name = interned(&mut d)?;
                let subst = d.tys()?;
                let origins = d.tys()?;
                InstFnKind::Free {
                    name,
                    subst,
                    origins,
                }
            }
            1 => {
                let data = interned(&mut d)?;
                let name = interned(&mut d)?;
                let subst = d.tys()?;
                let origins = d.tys()?;
                InstFnKind::Method {
                    data,
                    name,
                    subst,
                    origins,
                }
            }
            3 => {
                let name = interned(&mut d)?;
                InstFnKind::HostThunk { name }
            }
            t => return Err(format!("bad instantiation fn kind tag {t}")),
        };
        inst_fns.push(InstFn { owner, kind, fid });
    }
    // the exports (v16): names are checked against the rebuilt interner
    // at read, every id against the tables above — a bad binary never
    // reaches the VM
    let exports = decode_exports(&mut d, &interner, funcs.len(), ifaces.len())?;
    // the templates section (v22): every row validated against the
    // tables the binary carries — names against the rebuilt interner,
    // fids against the func table, parameter indexes against the row's
    // own placeholder list, type ids against the carried scope blocks
    let (template_first_fid, template_end_fid, templates, template_stubs) =
        decode_templates(&mut d, &interner, &exports, funcs.len())?;
    Ok(Program {
        name,
        scope: 0,
        interner,
        exports,
        types,
        ifaces,
        iface_slots,
        type_impls,
        vtables,
        disposal_impls,
        consts,
        funcs,
        entry_points,
        inst_types,
        inst_fns,
        templates,
        template_stubs,
        template_first_fid,
        template_end_fid,
    })
}

/// The templates section (v22) — the decode side of the encode's tail:
/// `(first fid, rows, stubs)`.
fn decode_templates(
    d: &mut Dec,
    interner: &Interner,
    exports: &ModuleExports,
    funcs_len: usize,
) -> Result<(u32, u32, Vec<TemplateRow>, Vec<TemplateStub>), String> {
    let first = d.u32()?;
    let end = d.u32()?;
    if first as usize > funcs_len {
        return Err(format!(
            "bad template window (first fid {first} outside the func table, which carries {funcs_len})"
        ));
    }
    if end < first || end as usize > funcs_len {
        return Err(format!(
            "bad template window (end {end} outside [first {first}, the func table's {funcs_len}])"
        ));
    }
    let names_len = interner.names().len();
    let name = |id: IdentId| -> Result<IdentId, String> {
        if id.0 as usize >= names_len {
            return Err(format!(
                "bad template name id {} (the name table carries {names_len})",
                id.0
            ));
        }
        Ok(id)
    };
    // placeholder rows live in the exporter's carried blocks — the same
    // law the exports' type ids speak (boot passes, everything else
    // must land inside a carried scope block)
    let ntypes = exports.types.len();
    let ty = |t: TypeId| -> Result<(), String> {
        let scope = crate::scope_of(t);
        if scope == crate::id::BOOT_SCOPE {
            if (t as usize) < TypeTable::boot().types.len() {
                return Ok(());
            }
            return Err(format!("bad template type id {t} (outside the boot table)"));
        }
        match exports.scope_blocks.iter().find(|&&(b, _)| b == scope) {
            Some(&(_, off)) => {
                let dense = off as u64 + crate::local_of(t) as u64;
                if dense < ntypes as u64 {
                    Ok(())
                } else {
                    Err(format!(
                        "bad template type id {t} (outside scope {scope}'s block)"
                    ))
                }
            }
            None => Err(format!(
                "bad template type id {t} (no carried block for scope {scope})"
            )),
        }
    };
    let n = d.u32()? as usize;
    let mut rows = Vec::with_capacity(n);
    for _ in 0..n {
        let kind = match d.u8()? {
            0 => TemplateKind::Free {
                name: name(IdentId(d.u32()?))?,
            },
            1 => {
                let data = name(IdentId(d.u32()?))?;
                let name = name(IdentId(d.u32()?))?;
                TemplateKind::Method { data, name }
            }
            t => return Err(format!("bad template kind tag {t}")),
        };
        let param_rows = d.tys()?;
        for &p in &param_rows {
            ty(p)?;
        }
        let nbounds = d.u32()? as usize;
        let mut bounds = Vec::with_capacity(nbounds);
        for _ in 0..nbounds {
            bounds.push(name(IdentId(d.u32()?))?);
        }
        let fid = d.u32()?;
        if fid as usize >= funcs_len || fid < first {
            return Err(format!(
                "bad template row (fid {fid} outside the template window [{first}, {funcs_len}))"
            ));
        }
        rows.push(TemplateRow {
            kind,
            param_rows,
            bounds,
            fid,
        });
    }
    let nstubs = d.u32()? as usize;
    let mut stubs = Vec::with_capacity(nstubs);
    for _ in 0..nstubs {
        let sfid = d.u32()?;
        if sfid as usize >= funcs_len || sfid < first {
            return Err(format!(
                "bad template stub (fid {sfid} outside the template window [{first}, {funcs_len}))"
            ));
        }
        let param = d.u32()?;
        ty(param)?;
        let member = name(IdentId(d.u32()?))?;
        stubs.push(TemplateStub {
            fid: sfid,
            param,
            member,
        });
    }
    Ok((first, end, rows, stubs))
}

/// The exports section (v16) — the decode side of [`encode_exports`],
/// same wire order. `exports.names` is a clone of the program's rebuilt
/// interner: the compiler mounts a clone of it too (`ModuleExports::names`),
/// so every export id is an id into the one table.
fn decode_exports(
    d: &mut Dec,
    interner: &Interner,
    funcs_len: usize,
    traits_len: usize,
) -> Result<ModuleExports, String> {
    let names_len = interner.names().len();
    // a name in the exports must be interned in the table the binary carries —
    // `Interner::name` would panic on anything else
    let name = |d: &mut Dec| -> Result<IdentId, String> {
        let id = IdentId(d.u32()?);
        if id.0 as usize >= names_len {
            return Err(format!(
                "bad export row: name id {} (the name table carries {names_len})",
                id.0
            ));
        }
        Ok(id)
    };
    let mut s = ModuleExports {
        names: interner.clone(),
        ..Default::default()
    };
    // funcs
    let n = d.u32()? as usize;
    s.funcs = Vec::with_capacity(n);
    for _ in 0..n {
        let fname = name(d)?;
        let params = d.tys()?;
        let ret = d.u32()?;
        let local = d.u32()?;
        let scope = if d.u8()? != 0 { Some(d.u16()?) } else { None };
        let is_async = d.u8()? != 0;
        let host = if d.u8()? != 0 { Some(name(d)?) } else { None };
        let type_params = d.u32()?;
        let gated_origin = d.u8()? != 0;
        let tag = d.u8()?;
        let linkage =
            Linkage::from_tag(tag).ok_or_else(|| format!("bad export row: linkage tag {tag}"))?;
        s.funcs.push(ExportedFn {
            name: fname,
            params,
            ret,
            local,
            scope,
            is_async,
            host,
            type_params,
            gated_origin,
            linkage,
        });
    }
    // consts
    let n = d.u32()? as usize;
    s.consts = Vec::with_capacity(n);
    for _ in 0..n {
        let cname = name(d)?;
        let ty = d.u32()?;
        let bits = d.u64()?;
        s.consts.push(ExportedConst {
            name: cname,
            ty,
            bits,
        });
    }
    // the carried type descriptors — the program type table's encoding
    let n = d.u32()? as usize;
    s.types = Vec::with_capacity(n);
    for _ in 0..n {
        let tname = name(d)?;
        let kind = decode_kind(d)?;
        s.types.push(RutType { name: tname, kind });
    }
    // scope blocks
    let n = d.u32()? as usize;
    s.scope_blocks = Vec::with_capacity(n);
    for _ in 0..n {
        let scope = d.u16()?;
        let off = d.u32()?;
        s.scope_blocks.push((scope, off));
    }
    // type exports
    let n = d.u32()? as usize;
    s.type_exports = Vec::with_capacity(n);
    for _ in 0..n {
        let tname = name(d)?;
        let local = d.u32()?;
        let is_generic = d.u8()? != 0;
        let nparams = d.u32()? as usize;
        let mut params = Vec::with_capacity(nparams);
        for _ in 0..nparams {
            params.push(name(d)?);
        }
        let scope = if d.u8()? != 0 { Some(d.u16()?) } else { None };
        let owner = if d.u8()? != 0 { Some(name(d)?) } else { None };
        let tag = d.u8()?;
        let linkage =
            Linkage::from_tag(tag).ok_or_else(|| format!("bad export row: linkage tag {tag}"))?;
        let nimpls = d.u32()? as usize;
        let mut impls = Vec::with_capacity(nimpls);
        for _ in 0..nimpls {
            impls.push(d.u32()?);
        }
        let gated_origin = d.u8()? != 0;
        s.type_exports.push(ExportedType {
            name: tname,
            local,
            is_generic,
            params,
            scope,
            owner,
            impls,
            gated_origin,
            linkage,
        });
    }
    // exported generic fns
    let n = d.u32()? as usize;
    s.fn_generics = Vec::with_capacity(n);
    for _ in 0..n {
        let gname = name(d)?;
        let nparams = d.u32()? as usize;
        let mut params = Vec::with_capacity(nparams);
        for _ in 0..nparams {
            params.push(name(d)?);
        }
        let mut args = Vec::new();
        for _ in 0..(d.u32()? as usize) {
            args.push(d.u32()?);
        }
        let ret = d.u32()?;
        let owner = if d.u8()? != 0 { Some(name(d)?) } else { None };
        let gated_origin = d.u8()? != 0;
        s.fn_generics.push(ExportedGenericFn {
            name: gname,
            params,
            args,
            ret,
            owner,
            gated_origin,
        });
    }
    // trait decls
    let n = d.u32()? as usize;
    s.ifaces = Vec::with_capacity(n);
    for _ in 0..n {
        let local = d.u32()?;
        let tname = name(d)?;
        let generics = d.u32()? as usize;
        let nmethods = d.u32()? as usize;
        let mut methods = Vec::with_capacity(nmethods);
        for _ in 0..nmethods {
            let mname = name(d)?;
            let params = d.tys()?;
            let ret = d.u32()?;
            let is_async = d.u8()? != 0;
            methods.push(IfaceMethod {
                name: mname,
                params,
                ret,
                is_async,
            });
        }
        s.ifaces.push(ExportedIface {
            local,
            name: tname,
            generics,
            methods,
        });
    }
    // inherent impls (struct methods): one row per struct with methods —
    // v16 reserved the table (zero rows) so this population rides the
    // same format version
    let ninherent = d.u32()? as usize;
    s.inherents = Vec::with_capacity(ninherent);
    for _ in 0..ninherent {
        let target = d.u32()?;
        let nmeths = d.u32()? as usize;
        let mut methods = Vec::with_capacity(nmeths);
        for _ in 0..nmeths {
            let mname = name(d)?;
            let mut params = Vec::new();
            for _ in 0..(d.u32()? as usize) {
                params.push(d.u32()?);
            }
            let ret = d.u32()?;
            let local = d.u32()?;
            // v20: the designated-slot marker — {0, 1} only since v31
            // (codes 2/3 are withdrawn, never re-meaninged; an artifact
            // that forced past the version byte still dies here, the
            // v12 bad-opcode precedent)
            let marker = d.u8()?;
            if marker > MARKER_DISPOSAL {
                return Err(format!(
                    "bad marker code {marker} — the designated-slot set is {{0, 1}}"
                ));
            }
            let mut generics = Vec::new();
            for _ in 0..(d.u32()? as usize) {
                generics.push(name(d)?);
            }
            methods.push(ExportedMethod {
                name: mname,
                params,
                ret,
                local,
                generics,
                marker,
            });
        }
        s.inherents.push(ExportedInherent { target, methods });
    }
    validate_exports(&s, TypeTable::boot().types.len(), funcs_len, traits_len)?;
    Ok(s)
}

/// Every id a decoded export row carries must resolve inside the
/// program the binary carries — a bad binary never reaches the VM (the
/// law the version byte, the opcode guards, and the table bounds
/// already enforce). Names were checked at read; type ids are the
/// exporter's packed `(scope, local)` spellings — boot ids are shared,
/// everything else must land inside a carried scope block; fn refs and
/// trait locals are the exporter's module-local ids. A v27 `pub use`
/// re-export row is the exception: its fn `local` names the DECLARING
/// unit's fn table (the row's `scope` tag names that unit), so only an
/// unscoped row is bounded against this program's own `funcs_len` — the
/// declaring unit's bound is link's (`final_func_base`).
fn validate_exports(
    s: &ModuleExports,
    boot: usize,
    funcs_len: usize,
    traits_len: usize,
) -> Result<(), String> {
    let types_len = s.types.len();
    for &(scope, off) in &s.scope_blocks {
        if scope == crate::id::BOOT_SCOPE {
            return Err(format!(
                "bad scope block (scope {scope} is the shared boot table)"
            ));
        }
        if off as usize > types_len {
            return Err(format!(
                "bad scope block (scope {scope}, offset {off} outside the carried types)"
            ));
        }
    }
    let ty = |t: TypeId| -> Result<(), String> {
        let scope = crate::scope_of(t);
        if scope == crate::id::BOOT_SCOPE {
            if (t as usize) < boot {
                return Ok(());
            }
            return Err(format!(
                "bad export row: type id {t} (outside the boot table)"
            ));
        }
        match s.scope_blocks.iter().find(|&&(b, _)| b == scope) {
            Some(&(_, off)) => {
                let dense = off as u64 + crate::local_of(t) as u64;
                if dense < types_len as u64 {
                    Ok(())
                } else {
                    Err(format!(
                        "bad export row: type id {t} (outside scope {scope}'s block)"
                    ))
                }
            }
            None => Err(format!(
                "bad export row: type id {t} (no carried block for scope {scope})"
            )),
        }
    };
    for f in &s.funcs {
        for &p in &f.params {
            ty(p)?;
        }
        ty(f.ret)?;
        // a v27 re-export row's `local` names the DECLARING unit's fn
        // table (its `scope` tag names that unit), not this program's
        // own `funcs_len` — the bound cannot be checked here; LINK owns
        // it (`final_func_base`). An ordinary row (no scope tag) is this
        // program's own fn and stays bounded.
        if f.scope.is_none() && f.local as usize >= funcs_len {
            let fname = s.names.name(f.name);
            return Err(format!(
                "bad exported fn `{fname}` (local {} outside the func table)",
                f.local
            ));
        }
    }
    for c in &s.consts {
        ty(c.ty)?;
    }
    for t in &s.ifaces {
        if t.local as usize >= traits_len {
            let tname = s.names.name(t.name);
            return Err(format!(
                "bad exported interface `{tname}` (local {} outside the iface table)",
                t.local
            ));
        }
        for m in &t.methods {
            for &p in &m.params {
                ty(p)?;
            }
            ty(m.ret)?;
        }
    }
    // a type export's `local` names a row inside the carried type block.
    // The coarse total is the honest bound: the row carries no scope
    // tag, so a per-block bound would need one (the funcs lane's
    // re-export caveat).
    for t in &s.type_exports {
        for &imp in &t.impls {
            ty(imp)?;
        }
        match t.scope {
            // a scoped row names a packed id (the boot-table alias rows
            // spell `Some(BOOT_SCOPE)`, a `pub use` row its declaring unit):
            // validate through the same packed-id door as every other type
            // reference, not against this program's carried block.
            Some(scope) => ty(crate::id::pack(scope, t.local))?,
            None => {
                if t.local as usize >= types_len {
                    let tname = s.names.name(t.name);
                    return Err(format!(
                        "bad exported type `{tname}` (local {} outside the carried types)",
                        t.local
                    ));
                }
            }
        }
    }
    Ok(())
}

fn decode_kind(d: &mut Dec) -> Result<TyKind, String> {
    Ok(match d.u8()? {
        0 => TyKind::Nil,
        1 => TyKind::Prim(match d.u8()? {
            0 => PrimTy::U8,
            1 => PrimTy::U16,
            2 => PrimTy::U32,
            3 => PrimTy::U64,
            4 => PrimTy::I8,
            5 => PrimTy::I16,
            6 => PrimTy::I32,
            7 => PrimTy::I64,
            8 => PrimTy::F32,
            9 => PrimTy::F64,
            10 => PrimTy::Bool,
            t => return Err(format!("bad prim tag {t}")),
        }),
        2 => TyKind::Str,
        12 => TyKind::Bytes,
        4 => TyKind::Array { elem: d.u32()? },
        20 => TyKind::Map {
            key: d.u32()?,
            val: d.u32()?,
        },
        5 => {
            let n = d.u32()? as usize;
            let mut members = Vec::with_capacity(n);
            for _ in 0..n {
                let m = IdentId(d.u32()?);
                let v = d.i64()?;
                members.push((m, v));
            }
            TyKind::Enum { members }
        }
        8 => {
            let n = d.u32()? as usize;
            let mut fields = Vec::with_capacity(n);
            for _ in 0..n {
                let name = IdentId(d.u32()?);
                let ty = d.u32()?;
                let vis = FieldVis::from_tag(d.u8()?)
                    .ok_or_else(|| "bad field vis tag (under a Struct row)".to_string())?;
                let is_const = match d.u8()? {
                    0 => false,
                    1 => true,
                    _ => return Err("bad field const tag (under a Struct row)".to_string()),
                };
                fields.push(FieldInfo {
                    name,
                    ty,
                    vis,
                    is_const,
                });
            }
            TyKind::Struct { fields }
        }
        // the async frame (tag 21) — the `host` poll-lane byte, then
        // tag 8's per-field bytes verbatim
        21 => {
            let host = match d.u8()? {
                0 => false,
                1 => true,
                _ => return Err("bad async-frame host tag".to_string()),
            };
            let n = d.u32()? as usize;
            let mut fields = Vec::with_capacity(n);
            for _ in 0..n {
                let name = IdentId(d.u32()?);
                let ty = d.u32()?;
                let vis = FieldVis::from_tag(d.u8()?)
                    .ok_or_else(|| "bad field vis tag (under an AsyncFrame row)".to_string())?;
                let is_const = match d.u8()? {
                    0 => false,
                    1 => true,
                    _ => return Err("bad field const tag (under an AsyncFrame row)".to_string()),
                };
                fields.push(FieldInfo {
                    name,
                    ty,
                    vis,
                    is_const,
                });
            }
            TyKind::AsyncFrame { fields, host }
        }
        9 => TyKind::IfaceObj { iface_id: d.u32()? },
        10 => TyKind::Opaque,
        11 => {
            let params = d.tys()?;
            let ret = d.u32()?;
            TyKind::Fn { params, ret }
        }
        13 => TyKind::Opt { elem: d.u32()? },
        // the poison type (the tykind-err lane) — see `encode_kind`'s arm
        19 => TyKind::Err,
        t => return Err(format!("bad type kind tag {t}")),
    })
}

fn encode_op(e: &mut Enc, op: &Op) {
    match op {
        Op::Mov { dst, src } => {
            e.u8(0);
            e.u16(*dst);
            e.u16(*src);
        }
        Op::MovRef { dst, src } => {
            e.u8(1);
            e.u16(*dst);
            e.u16(*src);
        }
        Op::Const { dst, k } => {
            e.u8(2);
            e.u16(*dst);
            e.u32(*k);
        }
        Op::ConstRaw { dst, bits } => {
            e.u8(3);
            e.u16(*dst);
            e.u64(*bits);
        }
        Op::Not { dst, a } => {
            e.u8(8);
            e.u16(*dst);
            e.u16(*a);
        }
        Op::AddF { prim, dst, a, b } => {
            e.u8(50);
            e.u8(prim.to_u8());
            e.u16(*dst);
            e.u16(*a);
            e.u16(*b);
        }
        Op::SubF { prim, dst, a, b } => {
            e.u8(51);
            e.u8(prim.to_u8());
            e.u16(*dst);
            e.u16(*a);
            e.u16(*b);
        }
        Op::MulF { prim, dst, a, b } => {
            e.u8(52);
            e.u8(prim.to_u8());
            e.u16(*dst);
            e.u16(*a);
            e.u16(*b);
        }
        Op::DivF { prim, dst, a, b } => {
            e.u8(53);
            e.u8(prim.to_u8());
            e.u16(*dst);
            e.u16(*a);
            e.u16(*b);
        }
        Op::ModF { prim, dst, a, b } => {
            e.u8(54);
            e.u8(prim.to_u8());
            e.u16(*dst);
            e.u16(*a);
            e.u16(*b);
        }
        Op::NegF { prim, dst, a } => {
            e.u8(55);
            e.u8(prim.to_u8());
            e.u16(*dst);
            e.u16(*a);
        }
        Op::EqF { dst, a, b } => {
            e.u8(56);
            e.u16(*dst);
            e.u16(*a);
            e.u16(*b);
        }
        Op::NeF { dst, a, b } => {
            e.u8(57);
            e.u16(*dst);
            e.u16(*a);
            e.u16(*b);
        }
        Op::LtF { dst, a, b } => {
            e.u8(58);
            e.u16(*dst);
            e.u16(*a);
            e.u16(*b);
        }
        Op::GtF { dst, a, b } => {
            e.u8(59);
            e.u16(*dst);
            e.u16(*a);
            e.u16(*b);
        }
        Op::LeF { dst, a, b } => {
            e.u8(60);
            e.u16(*dst);
            e.u16(*a);
            e.u16(*b);
        }
        Op::GeF { dst, a, b } => {
            e.u8(61);
            e.u16(*dst);
            e.u16(*a);
            e.u16(*b);
        }
        Op::AddI { prim, dst, a, b } => {
            e.u8(62);
            e.u8(prim.to_u8());
            e.u16(*dst);
            e.u16(*a);
            e.u16(*b);
        }
        Op::SubI { prim, dst, a, b } => {
            e.u8(63);
            e.u8(prim.to_u8());
            e.u16(*dst);
            e.u16(*a);
            e.u16(*b);
        }
        Op::MulI { prim, dst, a, b } => {
            e.u8(64);
            e.u8(prim.to_u8());
            e.u16(*dst);
            e.u16(*a);
            e.u16(*b);
        }
        Op::DivI { prim, dst, a, b } => {
            e.u8(65);
            e.u8(prim.to_u8());
            e.u16(*dst);
            e.u16(*a);
            e.u16(*b);
        }
        Op::ModI { prim, dst, a, b } => {
            e.u8(66);
            e.u8(prim.to_u8());
            e.u16(*dst);
            e.u16(*a);
            e.u16(*b);
        }
        Op::WAddI { prim, dst, a, b } => {
            e.u8(67);
            e.u8(prim.to_u8());
            e.u16(*dst);
            e.u16(*a);
            e.u16(*b);
        }
        Op::WSubI { prim, dst, a, b } => {
            e.u8(68);
            e.u8(prim.to_u8());
            e.u16(*dst);
            e.u16(*a);
            e.u16(*b);
        }
        Op::WMulI { prim, dst, a, b } => {
            e.u8(69);
            e.u8(prim.to_u8());
            e.u16(*dst);
            e.u16(*a);
            e.u16(*b);
        }
        Op::AndI { prim, dst, a, b } => {
            e.u8(72);
            e.u8(prim.to_u8());
            e.u16(*dst);
            e.u16(*a);
            e.u16(*b);
        }
        Op::OrI { prim, dst, a, b } => {
            e.u8(73);
            e.u8(prim.to_u8());
            e.u16(*dst);
            e.u16(*a);
            e.u16(*b);
        }
        Op::XorI { prim, dst, a, b } => {
            e.u8(74);
            e.u8(prim.to_u8());
            e.u16(*dst);
            e.u16(*a);
            e.u16(*b);
        }
        Op::ShlI { prim, dst, a, b } => {
            e.u8(75);
            e.u8(prim.to_u8());
            e.u16(*dst);
            e.u16(*a);
            e.u16(*b);
        }
        Op::ShrI { prim, dst, a, b } => {
            e.u8(76);
            e.u8(prim.to_u8());
            e.u16(*dst);
            e.u16(*a);
            e.u16(*b);
        }
        Op::WrapShlI { prim, dst, a, b } => {
            e.u8(77);
            e.u8(prim.to_u8());
            e.u16(*dst);
            e.u16(*a);
            e.u16(*b);
        }
        Op::EqI { prim, dst, a, b } => {
            e.u8(78);
            e.u8(prim.to_u8());
            e.u16(*dst);
            e.u16(*a);
            e.u16(*b);
        }
        Op::NeI { prim, dst, a, b } => {
            e.u8(79);
            e.u8(prim.to_u8());
            e.u16(*dst);
            e.u16(*a);
            e.u16(*b);
        }
        Op::LtI { prim, dst, a, b } => {
            e.u8(80);
            e.u8(prim.to_u8());
            e.u16(*dst);
            e.u16(*a);
            e.u16(*b);
        }
        Op::GtI { prim, dst, a, b } => {
            e.u8(81);
            e.u8(prim.to_u8());
            e.u16(*dst);
            e.u16(*a);
            e.u16(*b);
        }
        Op::LeI { prim, dst, a, b } => {
            e.u8(82);
            e.u8(prim.to_u8());
            e.u16(*dst);
            e.u16(*a);
            e.u16(*b);
        }
        Op::GeI { prim, dst, a, b } => {
            e.u8(83);
            e.u8(prim.to_u8());
            e.u16(*dst);
            e.u16(*a);
            e.u16(*b);
        }
        Op::NegI { prim, dst, a } => {
            e.u8(84);
            e.u8(prim.to_u8());
            e.u16(*dst);
            e.u16(*a);
        }
        Op::StrCmp { eq, dst, a, b } => {
            e.u8(10);
            e.u8(*eq as u8);
            e.u16(*dst);
            e.u16(*a);
            e.u16(*b);
        }
        Op::RefEq { eq, dst, a, b } => {
            e.u8(11);
            e.u8(*eq as u8);
            e.u16(*dst);
            e.u16(*a);
            e.u16(*b);
        }
        Op::Jmp { target } => {
            e.u8(12);
            e.u32(*target);
        }
        Op::Br {
            cond,
            then_t,
            else_t,
        } => {
            e.u8(13);
            e.u16(*cond);
            e.u32(*then_t);
            e.u32(*else_t);
        }
        Op::BrTable {
            idx,
            table_off,
            count,
            default,
        } => {
            e.u8(14);
            e.u16(*idx);
            e.u32(*table_off);
            e.u16(*count);
            e.u32(*default);
        }
        Op::Call {
            func,
            argv_off,
            argc,
            dst,
        } => {
            e.u8(15);
            e.u32(*func);
            e.u32(*argv_off);
            e.u16(*argc);
            e.u16(*dst);
        }
        Op::CallI {
            slot,
            argv_off,
            argc,
            dst,
        } => {
            e.u8(17);
            e.u32(*slot);
            e.u32(*argv_off);
            e.u16(*argc);
            e.u16(*dst);
        }
        Op::CallNat {
            nat,
            recv,
            argv_off,
            argc,
            dst,
        } => {
            e.u8(18);
            e.u8(*nat as u8);
            e.u16(*recv);
            e.u32(*argv_off);
            e.u16(*argc);
            e.u16(*dst);
        }
        Op::CallFn {
            fval,
            argv_off,
            argc,
            dst,
        } => {
            e.u8(19);
            e.u16(*fval);
            e.u32(*argv_off);
            e.u16(*argc);
            e.u16(*dst);
        }
        Op::Ret { val } => {
            e.u8(20);
            e.u8opt(val);
        }
        Op::NewCell { dst, ty } => {
            e.u8(21);
            e.u16(*dst);
            e.u32(*ty);
        }
        Op::MakeRecord {
            dst,
            ty,
            argv_off,
            argc,
        } => {
            e.u8(49);
            e.u16(*dst);
            e.u32(*ty);
            e.u32(*argv_off);
            e.u16(*argc);
        }
        Op::GetF {
            dst,
            obj,
            field,
            repr,
        } => {
            e.u8(22);
            e.u16(*dst);
            e.u16(*obj);
            e.u32(*field);
            e.u8(repr.to_u8());
        }
        Op::SetF {
            obj,
            field,
            val,
            repr,
        } => {
            e.u8(23);
            e.u16(*obj);
            e.u32(*field);
            e.u16(*val);
            e.u8(repr.to_u8());
        }
        Op::Own { dst, src, ty } => {
            e.u8(24);
            e.u16(*dst);
            e.u16(*src);
            e.u32(*ty);
        }
        Op::MakeOpt { dst, src, ty } => {
            e.u8(89);
            e.u16(*dst);
            e.u16(*src);
            e.u32(*ty);
        }
        Op::WeakNew { dst, src, ty } => {
            e.u8(92);
            e.u16(*dst);
            e.u16(*src);
            e.u32(*ty);
        }
        Op::WeakUpgrade { recv, dst, ty } => {
            e.u8(93);
            e.u16(*recv);
            e.u16(*dst);
            e.u32(*ty);
        }
        Op::DecodeUtf8 { dst, src, ty } => {
            e.u8(94);
            e.u16(*dst);
            e.u16(*src);
            e.u32(*ty);
        }
        Op::ArrNew { dst, ty, len, repr } => {
            e.u8(25);
            e.u16(*dst);
            e.u32(*ty);
            e.u16(*len);
            e.u8(repr.to_u8());
        }
        Op::ArrLit {
            dst,
            ty,
            argv_off,
            argc,
        } => {
            e.u8(26);
            e.u16(*dst);
            e.u32(*ty);
            e.u32(*argv_off);
            e.u16(*argc);
        }
        Op::ArrGet {
            dst,
            arr,
            idx,
            repr,
        } => {
            e.u8(27);
            e.u16(*dst);
            e.u16(*arr);
            e.u16(*idx);
            e.u8(repr.to_u8());
        }
        Op::ArrSet {
            arr,
            idx,
            val,
            repr,
        } => {
            e.u8(28);
            e.u16(*arr);
            e.u16(*idx);
            e.u16(*val);
            e.u8(repr.to_u8());
        }
        Op::EnumNew { dst, ty, member } => {
            e.u8(29);
            e.u16(*dst);
            e.u32(*ty);
            e.u32(*member);
        }
        Op::TidOf { dst, obj } => {
            e.u8(38);
            e.u16(*dst);
            e.u16(*obj);
        }
        Op::Unbox { dst, box_, ty } => {
            e.u8(41);
            e.u16(*dst);
            e.u16(*box_);
            e.u32(*ty);
        }
        Op::Box { dst, val, ty } => {
            e.u8(42);
            e.u16(*dst);
            e.u16(*val);
            e.u32(*ty);
        }
        Op::MakeClosure {
            dst,
            func,
            argv_off,
            argc,
        } => {
            e.u8(43);
            e.u16(*dst);
            e.u32(*func);
            e.u32(*argv_off);
            e.u16(*argc);
        }
        Op::Panic { msg } => {
            e.u8(44);
            e.u16(*msg);
        }
        Op::LoopHead => e.u8(46),
        Op::Conv { dst, src, from, to } => {
            e.u8(47);
            e.u16(*dst);
            e.u16(*src);
            e.u8(from.to_u8());
            e.u8(to.to_u8());
        }
        Op::StrCodeAt { dst, s, idx } => {
            e.u8(91);
            e.u16(*dst);
            e.u16(*s);
            e.u16(*idx);
        }
        Op::ArrayCmp { eq, dst, a, b } => {
            e.u8(85);
            e.u8(*eq as u8);
            e.u16(*dst);
            e.u16(*a);
            e.u16(*b);
        }
        Op::ArrGetF {
            dst,
            obj,
            field,
            idx,
            repr,
        } => {
            e.u8(87);
            e.u16(*dst);
            e.u16(*obj);
            e.u32(*field);
            e.u16(*idx);
            e.u8(repr.to_u8());
        }
        Op::ArrSetF {
            obj,
            field,
            idx,
            val,
            repr,
        } => {
            e.u8(88);
            e.u16(*obj);
            e.u32(*field);
            e.u16(*idx);
            e.u16(*val);
            e.u8(repr.to_u8());
        }
        Op::Pad { .. } => unreachable!("diagnostic-only variant"),
    }
}

fn decode_op(d: &mut Dec) -> Result<Op, String> {
    Ok(match d.u8()? {
        0 => Op::Mov {
            dst: d.u16()?,
            src: d.u16()?,
        },
        1 => Op::MovRef {
            dst: d.u16()?,
            src: d.u16()?,
        },
        2 => Op::Const {
            dst: d.u16()?,
            k: d.u32()?,
        },
        3 => Op::ConstRaw {
            dst: d.u16()?,
            bits: d.u64()?,
        },
        8 => Op::Not {
            dst: d.u16()?,
            a: d.u16()?,
        },
        10 => Op::StrCmp {
            eq: d.u8()? != 0,
            dst: d.u16()?,
            a: d.u16()?,
            b: d.u16()?,
        },
        11 => Op::RefEq {
            eq: d.u8()? != 0,
            dst: d.u16()?,
            a: d.u16()?,
            b: d.u16()?,
        },
        12 => Op::Jmp { target: d.u32()? },
        13 => Op::Br {
            cond: d.u16()?,
            then_t: d.u32()?,
            else_t: d.u32()?,
        },
        14 => Op::BrTable {
            idx: d.u16()?,
            table_off: d.u32()?,
            count: d.u16()?,
            default: d.u32()?,
        },
        15 => Op::Call {
            func: d.u32()?,
            argv_off: d.u32()?,
            argc: d.u16()?,
            dst: d.u16()?,
        },
        // tag 16 is WITHDRAWN (v36 — the `CallM` opcode; `Call` is the
        // one direct call): the fall-through answers `bad opcode`,
        // never re-meaninged (the v32 probe precedent)
        17 => Op::CallI {
            slot: d.u32()?,
            argv_off: d.u32()?,
            argc: d.u16()?,
            dst: d.u16()?,
        },
        18 => Op::CallNat {
            nat: nat(d.u8()?)?,
            recv: d.u16()?,
            argv_off: d.u32()?,
            argc: d.u16()?,
            dst: d.u16()?,
        },
        19 => Op::CallFn {
            fval: d.u16()?,
            argv_off: d.u32()?,
            argc: d.u16()?,
            dst: d.u16()?,
        },
        20 => Op::Ret { val: d.u8opt()? },
        21 => Op::NewCell {
            dst: d.u16()?,
            ty: d.u32()?,
        },
        22 => Op::GetF {
            dst: d.u16()?,
            obj: d.u16()?,
            field: d.u32()?,
            repr: repr(d.u8()?)?,
        },
        23 => Op::SetF {
            obj: d.u16()?,
            field: d.u32()?,
            val: d.u16()?,
            repr: repr(d.u8()?)?,
        },
        24 => Op::Own {
            dst: d.u16()?,
            src: d.u16()?,
            ty: d.u32()?,
        },
        89 => Op::MakeOpt {
            dst: d.u16()?,
            src: d.u16()?,
            ty: d.u32()?,
        },
        25 => Op::ArrNew {
            dst: d.u16()?,
            ty: d.u32()?,
            len: d.u16()?,
            repr: repr(d.u8()?)?,
        },
        26 => Op::ArrLit {
            dst: d.u16()?,
            ty: d.u32()?,
            argv_off: d.u32()?,
            argc: d.u16()?,
        },
        27 => Op::ArrGet {
            dst: d.u16()?,
            arr: d.u16()?,
            idx: d.u16()?,
            repr: repr(d.u8()?)?,
        },
        28 => Op::ArrSet {
            arr: d.u16()?,
            idx: d.u16()?,
            val: d.u16()?,
            repr: repr(d.u8()?)?,
        },
        29 => Op::EnumNew {
            dst: d.u16()?,
            ty: d.u32()?,
            member: d.u32()?,
        },
        38 => Op::TidOf {
            dst: d.u16()?,
            obj: d.u16()?,
        },
        41 => Op::Unbox {
            dst: d.u16()?,
            box_: d.u16()?,
            ty: d.u32()?,
        },
        42 => Op::Box {
            dst: d.u16()?,
            val: d.u16()?,
            ty: d.u32()?,
        },
        43 => Op::MakeClosure {
            dst: d.u16()?,
            func: d.u32()?,
            argv_off: d.u32()?,
            argc: d.u16()?,
        },
        44 => Op::Panic { msg: d.u16()? },
        46 => Op::LoopHead,
        47 => Op::Conv {
            dst: d.u16()?,
            src: d.u16()?,
            from: prim(d.u8()?)?,
            to: prim(d.u8()?)?,
        },
        91 => Op::StrCodeAt {
            dst: d.u16()?,
            s: d.u16()?,
            idx: d.u16()?,
        },
        92 => Op::WeakNew {
            dst: d.u16()?,
            src: d.u16()?,
            ty: d.u32()?,
        },
        93 => Op::WeakUpgrade {
            recv: d.u16()?,
            dst: d.u16()?,
            ty: d.u32()?,
        },
        94 => Op::DecodeUtf8 {
            dst: d.u16()?,
            src: d.u16()?,
            ty: d.u32()?,
        },
        49 => Op::MakeRecord {
            dst: d.u16()?,
            ty: d.u32()?,
            argv_off: d.u32()?,
            argc: d.u16()?,
        },
        50 => Op::AddF {
            prim: prim(d.u8()?)?,
            dst: d.u16()?,
            a: d.u16()?,
            b: d.u16()?,
        },
        51 => Op::SubF {
            prim: prim(d.u8()?)?,
            dst: d.u16()?,
            a: d.u16()?,
            b: d.u16()?,
        },
        52 => Op::MulF {
            prim: prim(d.u8()?)?,
            dst: d.u16()?,
            a: d.u16()?,
            b: d.u16()?,
        },
        53 => Op::DivF {
            prim: prim(d.u8()?)?,
            dst: d.u16()?,
            a: d.u16()?,
            b: d.u16()?,
        },
        54 => Op::ModF {
            prim: prim(d.u8()?)?,
            dst: d.u16()?,
            a: d.u16()?,
            b: d.u16()?,
        },
        55 => Op::NegF {
            prim: prim(d.u8()?)?,
            dst: d.u16()?,
            a: d.u16()?,
        },
        56 => Op::EqF {
            dst: d.u16()?,
            a: d.u16()?,
            b: d.u16()?,
        },
        57 => Op::NeF {
            dst: d.u16()?,
            a: d.u16()?,
            b: d.u16()?,
        },
        58 => Op::LtF {
            dst: d.u16()?,
            a: d.u16()?,
            b: d.u16()?,
        },
        59 => Op::GtF {
            dst: d.u16()?,
            a: d.u16()?,
            b: d.u16()?,
        },
        60 => Op::LeF {
            dst: d.u16()?,
            a: d.u16()?,
            b: d.u16()?,
        },
        61 => Op::GeF {
            dst: d.u16()?,
            a: d.u16()?,
            b: d.u16()?,
        },
        62 => Op::AddI {
            prim: prim(d.u8()?)?,
            dst: d.u16()?,
            a: d.u16()?,
            b: d.u16()?,
        },
        63 => Op::SubI {
            prim: prim(d.u8()?)?,
            dst: d.u16()?,
            a: d.u16()?,
            b: d.u16()?,
        },
        64 => Op::MulI {
            prim: prim(d.u8()?)?,
            dst: d.u16()?,
            a: d.u16()?,
            b: d.u16()?,
        },
        65 => Op::DivI {
            prim: prim(d.u8()?)?,
            dst: d.u16()?,
            a: d.u16()?,
            b: d.u16()?,
        },
        66 => Op::ModI {
            prim: prim(d.u8()?)?,
            dst: d.u16()?,
            a: d.u16()?,
            b: d.u16()?,
        },
        67 => Op::WAddI {
            prim: prim(d.u8()?)?,
            dst: d.u16()?,
            a: d.u16()?,
            b: d.u16()?,
        },
        68 => Op::WSubI {
            prim: prim(d.u8()?)?,
            dst: d.u16()?,
            a: d.u16()?,
            b: d.u16()?,
        },
        69 => Op::WMulI {
            prim: prim(d.u8()?)?,
            dst: d.u16()?,
            a: d.u16()?,
            b: d.u16()?,
        },
        72 => Op::AndI {
            prim: prim(d.u8()?)?,
            dst: d.u16()?,
            a: d.u16()?,
            b: d.u16()?,
        },
        73 => Op::OrI {
            prim: prim(d.u8()?)?,
            dst: d.u16()?,
            a: d.u16()?,
            b: d.u16()?,
        },
        74 => Op::XorI {
            prim: prim(d.u8()?)?,
            dst: d.u16()?,
            a: d.u16()?,
            b: d.u16()?,
        },
        75 => Op::ShlI {
            prim: prim(d.u8()?)?,
            dst: d.u16()?,
            a: d.u16()?,
            b: d.u16()?,
        },
        76 => Op::ShrI {
            prim: prim(d.u8()?)?,
            dst: d.u16()?,
            a: d.u16()?,
            b: d.u16()?,
        },
        77 => Op::WrapShlI {
            prim: prim(d.u8()?)?,
            dst: d.u16()?,
            a: d.u16()?,
            b: d.u16()?,
        },
        78 => Op::EqI {
            prim: prim(d.u8()?)?,
            dst: d.u16()?,
            a: d.u16()?,
            b: d.u16()?,
        },
        79 => Op::NeI {
            prim: prim(d.u8()?)?,
            dst: d.u16()?,
            a: d.u16()?,
            b: d.u16()?,
        },
        80 => Op::LtI {
            prim: prim(d.u8()?)?,
            dst: d.u16()?,
            a: d.u16()?,
            b: d.u16()?,
        },
        81 => Op::GtI {
            prim: prim(d.u8()?)?,
            dst: d.u16()?,
            a: d.u16()?,
            b: d.u16()?,
        },
        82 => Op::LeI {
            prim: prim(d.u8()?)?,
            dst: d.u16()?,
            a: d.u16()?,
            b: d.u16()?,
        },
        83 => Op::GeI {
            prim: prim(d.u8()?)?,
            dst: d.u16()?,
            a: d.u16()?,
            b: d.u16()?,
        },
        84 => Op::NegI {
            prim: prim(d.u8()?)?,
            dst: d.u16()?,
            a: d.u16()?,
        },
        85 => Op::ArrayCmp {
            eq: d.u8()? != 0,
            dst: d.u16()?,
            a: d.u16()?,
            b: d.u16()?,
        },
        87 => Op::ArrGetF {
            dst: d.u16()?,
            obj: d.u16()?,
            field: d.u32()?,
            idx: d.u16()?,
            repr: repr(d.u8()?)?,
        },
        88 => Op::ArrSetF {
            obj: d.u16()?,
            field: d.u32()?,
            idx: d.u16()?,
            val: d.u16()?,
            repr: repr(d.u8()?)?,
        },
        t => return Err(format!("bad opcode {t}")),
    })
}

fn prim(b: u8) -> Result<PrimTy, String> {
    PrimTy::from_u8(b).ok_or_else(|| format!("bad prim tag {b}"))
}

fn repr(b: u8) -> Result<Repr, String> {
    Repr::from_u8(b).ok_or_else(|| format!("bad repr tag {b}"))
}

fn nat(b: u8) -> Result<Nat, String> {
    Ok(match b {
        0 => Nat::Str,
        1 => Nat::Concat,
        2 => Nat::StrLen,
        3 => Nat::ArrLen,
        4 => Nat::StrJoin,
        5 => Nat::StrSlice,
        6 => Nat::ArrSlice,
        7 => Nat::CaptureTrace,
        8 => Nat::TraceLen,
        9 => Nat::TraceName,
        10 => Nat::TraceLine,
        11 => Nat::TraceCol,
        12 => Nat::TraceRender,
        13 => Nat::StrStartsWith,
        14 => Nat::StrFromCode,
        15 => Nat::BytesConcat,
        16 => Nat::DecodeUtf8Lossy,
        17 => Nat::ArrPush,
        18 => Nat::ArrPop,
        19 => Nat::TableNew,
        20 => Nat::TablePut,
        21 => Nat::TableGet,
        22 => Nat::TableHas,
        23 => Nat::TableRemove,
        24 => Nat::TableLen,
        25 => Nat::TableEntries,
        26 => Nat::F64Sqrt,
        27 => Nat::F64Floor,
        28 => Nat::F64Ceil,
        29 => Nat::F64Round,
        30 => Nat::F64Trunc,
        31 => Nat::F64Exp,
        32 => Nat::F64Ln,
        33 => Nat::F64Log2,
        34 => Nat::F64Log10,
        35 => Nat::F64Sin,
        36 => Nat::F64Cos,
        37 => Nat::F64Tan,
        38 => Nat::F64Asin,
        39 => Nat::F64Acos,
        40 => Nat::F64Atan,
        41 => Nat::F64Sinh,
        42 => Nat::F64Cosh,
        43 => Nat::F64Tanh,
        44 => Nat::F64Pow,
        45 => Nat::F64Atan2,
        46 => Nat::F64Hypot,
        47 => Nat::F64Copysign,
        48 => Nat::F64Fma,
        49 => Nat::F64Abs,
        50 => Nat::F64Min,
        51 => Nat::F64Max,
        52 => Nat::F64Signum,
        53 => Nat::F32Sqrt,
        54 => Nat::F32Floor,
        55 => Nat::F32Ceil,
        56 => Nat::F32Round,
        57 => Nat::F32Trunc,
        58 => Nat::F32Exp,
        59 => Nat::F32Ln,
        60 => Nat::F32Log2,
        61 => Nat::F32Log10,
        62 => Nat::F32Sin,
        63 => Nat::F32Cos,
        64 => Nat::F32Tan,
        65 => Nat::F32Asin,
        66 => Nat::F32Acos,
        67 => Nat::F32Atan,
        68 => Nat::F32Sinh,
        69 => Nat::F32Cosh,
        70 => Nat::F32Tanh,
        71 => Nat::F32Pow,
        72 => Nat::F32Atan2,
        73 => Nat::F32Hypot,
        74 => Nat::F32Copysign,
        75 => Nat::F32Fma,
        76 => Nat::F32Abs,
        77 => Nat::F32Min,
        78 => Nat::F32Max,
        79 => Nat::F32Signum,
        _ => return Err("bad nat tag".into()),
    })
}

// ---- little-endian encoder/decoder ----

#[derive(Default)]
pub(crate) struct Enc {
    pub(crate) out: Vec<u8>,
}
impl Enc {
    pub(crate) fn bytes(&mut self, b: &[u8]) {
        self.out.extend_from_slice(b);
    }
    fn u8(&mut self, v: u8) {
        self.out.push(v);
    }
    fn u16(&mut self, v: u16) {
        self.out.extend_from_slice(&v.to_le_bytes());
    }
    pub(crate) fn u32(&mut self, v: u32) {
        self.out.extend_from_slice(&v.to_le_bytes());
    }
    fn u64(&mut self, v: u64) {
        self.out.extend_from_slice(&v.to_le_bytes());
    }
    fn i64(&mut self, v: i64) {
        self.out.extend_from_slice(&v.to_le_bytes());
    }
    fn f64(&mut self, v: f64) {
        self.out.extend_from_slice(&v.to_le_bytes());
    }
    pub(crate) fn str(&mut self, s: &str) {
        self.u32(s.len() as u32);
        self.bytes(s.as_bytes());
    }
    fn tys(&mut self, v: &[TypeId]) {
        self.u32(v.len() as u32);
        for t in v {
            self.u32(*t);
        }
    }
    fn u16s(&mut self, v: &[u16]) {
        self.u32(v.len() as u32);
        for x in v {
            self.u16(*x);
        }
    }
    fn u32s(&mut self, v: &[u32]) {
        self.u32(v.len() as u32);
        for x in v {
            self.u32(*x);
        }
    }
    fn u8opt(&mut self, v: &Option<u16>) {
        match v {
            Some(x) => {
                self.u8(1);
                self.u16(*x);
            }
            None => self.u8(0),
        }
    }
}

pub(crate) struct Dec<'a> {
    b: &'a [u8],
    pub(crate) pos: usize,
}
impl<'a> Dec<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], String> {
        if self.pos + n > self.b.len() {
            return Err(format!(
                "truncated module binary (take {n} at pos {} of {})",
                self.pos,
                self.b.len()
            ));
        }
        let s = &self.b[self.pos..self.pos + n];
        self.pos += n;
        Ok(s)
    }
    pub(crate) fn bytes(&mut self, out: &mut [u8]) -> Result<(), String> {
        out.copy_from_slice(self.take(out.len())?);
        Ok(())
    }
    fn u8(&mut self) -> Result<u8, String> {
        Ok(self.take(1)?[0])
    }
    fn u16(&mut self) -> Result<u16, String> {
        let b = self.take(2)?;
        Ok(u16::from_le_bytes([b[0], b[1]]))
    }
    pub(crate) fn u32(&mut self) -> Result<u32, String> {
        let b = self.take(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
    fn u64(&mut self) -> Result<u64, String> {
        let b = self.take(8)?;
        Ok(u64::from_le_bytes([
            b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7],
        ]))
    }
    fn i64(&mut self) -> Result<i64, String> {
        Ok(self.u64()? as i64)
    }
    fn f64(&mut self) -> Result<f64, String> {
        Ok(f64::from_bits(self.u64()?))
    }
    pub(crate) fn str(&mut self) -> Result<String, String> {
        let n = self.u32()? as usize;
        let b = self.take(n)?;
        String::from_utf8(b.to_vec()).map_err(|_| "bad utf8 in binary".into())
    }
    fn tys(&mut self) -> Result<Vec<TypeId>, String> {
        let n = self.u32()? as usize;
        let mut v = Vec::with_capacity(n);
        for _ in 0..n {
            v.push(self.u32()?);
        }
        Ok(v)
    }
    fn u16s(&mut self) -> Result<Vec<u16>, String> {
        let n = self.u32()? as usize;
        let mut v = Vec::with_capacity(n);
        for _ in 0..n {
            v.push(self.u16()?);
        }
        Ok(v)
    }
    fn u32s(&mut self) -> Result<Vec<u32>, String> {
        let n = self.u32()? as usize;
        let mut v = Vec::with_capacity(n);
        for _ in 0..n {
            v.push(self.u32()?);
        }
        Ok(v)
    }
    fn u8opt(&mut self) -> Result<Option<u16>, String> {
        Ok(if self.u8()? != 0 {
            Some(self.u16()?)
        } else {
            None
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{TY_ERR, TY_F64, TY_I32, TY_NIL, TY_STR};

    fn sample() -> Program {
        let mut p = Program {
            name: "app:demo".into(),
            scope: 7,
            types: TypeTable::boot(),
            ..Program::default()
        };
        let point = p.interner.intern("Point");
        let x = p.interner.intern("x");
        let vid = p.interner.intern("Vec");
        let main = p.interner.intern("main");
        p.types.types.push(RutType {
            name: point,
            kind: TyKind::Struct {
                fields: vec![
                    FieldInfo {
                        name: x,
                        ty: TY_I32,
                        vis: FieldVis::Pub,
                        is_const: false,
                    },
                    FieldInfo {
                        name: vid,
                        ty: TY_STR,
                        vis: FieldVis::Pub,
                        is_const: false,
                    },
                ],
            },
        });
        p.ifaces.push(IfaceDesc {
            name: vid,
            methods: vec![IfaceMethod {
                name: sym::ITERATE,
                params: vec![],
                ret: TY_NIL,
                is_async: false,
            }],
        });
        p.funcs.push(FuncCode {
            name: main,
            params: vec![],
            ret: TY_I32,
            n_captures: 0,
            regs: vec![TY_I32],
            argv: vec![],
            labels: vec![],
            code: vec![],
            spans: vec![],
            pos: vec![],
            host_id: None,
        });
        p.entry_points.push((main, 0));
        p
    }

    #[test]
    fn encode_decode_round_trips_names_and_ids() {
        let p = sample();
        let bytes = encode(&p);
        let q = decode(&bytes).expect("decode");
        assert_eq!(q.funcs.len(), 1);
        assert_eq!(q.name_of(q.funcs[0].name), "main");
        assert_eq!(q.name_of(q.entry_points[0].0), "main");
        assert_eq!(q.type_name(TY_STR), "str");
        let data = &q.types.types[q.types.dense(boot_len()) as usize];
        assert_eq!(q.name_of(data.name), "Point");
        if let TyKind::Struct { fields } = &data.kind {
            assert_eq!(q.name_of(fields[0].name), "x");
            assert_eq!(q.name_of(fields[1].name), "Vec");
        } else {
            panic!("expected a record");
        }
        assert_eq!(q.ifaces[0].methods[0].name, sym::ITERATE);
    }

    #[test]
    fn encoding_is_deterministic() {
        // same AST + same dependency versions → byte-identical
        // binary. Two independent compiles of the same shape must agree.
        let a = encode(&sample());
        let b = encode(&sample());
        assert_eq!(a, b);
    }

    #[test]
    fn map_kind_round_trips_key_and_val() {
        // the map kind (tag 20) carries both leaves through the wire
        let mut p = sample();
        let name = p.interner.intern("map<str, i32>");
        let row = p.types.types.len() as u32;
        p.types.types.push(RutType {
            name,
            kind: TyKind::Map {
                key: TY_STR,
                val: TY_I32,
            },
        });
        let q = decode(&encode(&p)).expect("decode");
        let dense = q.types.dense(row) as usize;
        assert_eq!(
            q.types.types[dense].kind,
            TyKind::Map {
                key: TY_STR,
                val: TY_I32,
            }
        );
        assert_eq!(q.type_name(row), "map<str, i32>");
    }

    #[test]
    fn err_kind_tag_round_trips() {
        // the poison type's boot row rides the wire (the whole type
        // table encodes): kind tag 19 out, `TyKind::Err` back in. A
        // CLEAN compile never mints an `Err` row — this exercises the
        // tag arms directly through the boot prefix.
        let p = sample();
        let q = decode(&encode(&p)).expect("decode");
        assert_eq!(q.types.kind(TY_ERR), &TyKind::Err);
        assert_eq!(q.type_name(TY_ERR), "<err>");
    }

    #[test]
    fn async_frame_kind_round_trips_and_struct_stays_tag_8() {
        // the kind law's wire pin: an `AsyncFrame { host: true }` row
        // round-trips through tag 21 — host byte and field rows (the
        // same bytes tag 8 spells) all come back — while a `Struct`
        // row still decodes as the unchanged tag 8.
        let mut p = sample();
        let s0 = p.interner.intern("s0");
        let answer = p.interner.intern("answer");
        let frame_row = p.types.types.len() as u32;
        p.types.types.push(RutType {
            name: p.interner.intern("#hframe@probe"),
            kind: TyKind::AsyncFrame {
                host: true,
                fields: vec![
                    FieldInfo {
                        name: s0,
                        ty: TY_NIL,
                        vis: FieldVis::Pub,
                        is_const: false,
                    },
                    FieldInfo {
                        name: answer,
                        ty: TY_F64,
                        vis: FieldVis::Pub,
                        is_const: false,
                    },
                ],
            },
        });
        let struct_row = p.types.types.len() as u32;
        p.types.types.push(RutType {
            name: p.interner.intern("#hframe@decoy"),
            kind: TyKind::Struct { fields: vec![] },
        });
        let q = decode(&encode(&p)).expect("decode");
        assert_eq!(
            q.types.types[q.types.dense(frame_row) as usize].kind,
            TyKind::AsyncFrame {
                host: true,
                fields: vec![
                    FieldInfo {
                        name: s0,
                        ty: TY_NIL,
                        vis: FieldVis::Pub,
                        is_const: false,
                    },
                    FieldInfo {
                        name: answer,
                        ty: TY_F64,
                        vis: FieldVis::Pub,
                        is_const: false,
                    },
                ],
            },
            "tag 21 round-trips the host byte and the field rows"
        );
        assert_eq!(
            q.types.types[q.types.dense(struct_row) as usize].kind,
            TyKind::Struct { fields: vec![] },
            "a Struct row still decodes as tag 8"
        );
    }

    #[test]
    fn exports_round_trip_row_for_row() {
        // v16: `Program.exports` is on the wire — decode(encode(p)).exports
        // == p.exports, every row, both ABI lists, ambient bits included
        let mut p = sample();
        let double = p.interner.intern("double");
        let sleep = p.interner.intern("sleep");
        let pi = p.interner.intern("PI");
        let area = p.interner.intern("area");
        let point = p.interner.lookup("Point").unwrap();
        let shape = p.interner.lookup("Vec").unwrap();
        p.exports.funcs.push(ExportedFn {
            name: double,
            params: vec![TY_I32],
            ret: TY_I32,
            local: 0,
            scope: None,
            is_async: false,
            host: None,
            type_params: 0,
            gated_origin: false,
            linkage: Linkage::Plain,
        });
        // a host row: the async lane + the registration name (decl and
        // native modules only)
        p.exports.funcs.push(ExportedFn {
            name: sleep,
            params: vec![],
            ret: TY_NIL,
            local: 0,
            scope: None,
            is_async: true,
            host: Some(p.interner.intern("rt::sleep")),
            type_params: 0,
            gated_origin: false,
            linkage: Linkage::Host,
        });
        p.exports.consts.push(ExportedConst {
            name: pi,
            ty: TY_F64,
            bits: 3.5f64.to_bits(),
        });
        // the carried non-boot descriptors: exactly the Point block
        p.exports.types = p.types.types[boot_len() as usize..].to_vec();
        p.exports.scope_blocks.push((7, 0));
        p.exports.type_exports.push(ExportedType {
            name: point,
            local: 0,
            is_generic: false,
            params: Vec::new(),
            scope: None,
            owner: None,
            impls: Vec::new(),
            gated_origin: false,
            linkage: Linkage::Plain,
        });
        p.exports.ifaces.push(ExportedIface {
            local: 0,
            name: shape,
            generics: 0,
            methods: vec![IfaceMethod {
                name: area,
                params: vec![TY_I32],
                ret: TY_NIL,
                is_async: false,
            }],
        });
        // the producer's law (the compiler mounts a clone of the
        // program interner — `ModuleExports::names`): the exports' names
        // ARE the program's
        p.exports.names = p.interner.clone();

        let bytes = encode(&p);
        let q = decode(&bytes).expect("decode");
        assert_eq!(q.exports, p.exports);
        // the decoded exports share the program's rebuilt interner —
        // its names are ids into the one table, like the compiler's
        assert_eq!(q.exports.names, q.interner);
    }

    #[test]
    fn wire_roundtrip_carries_impls_and_flags() {
        // v29: the type export row carries its declared impl rows,
        // `IfaceMethod` its receiver-first signature + async flag, and
        // the program its `type_impls` declaration pairs.
        let mut p = sample();
        let point = p.interner.lookup("Point").unwrap();
        let shape = p.interner.lookup("Vec").unwrap();
        let obj_name = p.interner.intern("[interface] Vec");
        let obj = p.types.intern(RutType {
            name: obj_name,
            kind: TyKind::IfaceObj { iface_id: 0 },
        });
        let obj_packed = crate::id::pack(7, obj - boot_len());
        // the receiver IS params[0]: the interface member's receiver is
        // its own object type
        p.ifaces[0].methods[0].params = vec![obj_packed];
        p.ifaces[0].methods[0].is_async = true;
        p.type_impls.push((crate::id::pack(7, 0), 0));
        p.exports.types = p.types.types[boot_len() as usize..].to_vec();
        p.exports.scope_blocks.push((7, 0));
        p.exports.type_exports.push(ExportedType {
            name: point,
            local: 0,
            is_generic: false,
            params: Vec::new(),
            scope: None,
            owner: None,
            impls: vec![obj_packed],
            gated_origin: false,
            linkage: Linkage::Plain,
        });
        p.exports.ifaces.push(ExportedIface {
            local: 0,
            name: shape,
            generics: 0,
            methods: vec![IfaceMethod {
                name: sym::ITERATE,
                params: vec![obj_packed],
                ret: TY_NIL,
                is_async: true,
            }],
        });
        p.exports.names = p.interner.clone();
        let q = decode(&encode(&p)).expect("decode");
        assert_eq!(q.type_impls, vec![(crate::id::pack(7, 0), 0)]);
        assert_eq!(q.exports.type_exports[0].impls, vec![obj_packed]);
        // the receiver rides the signature: params[0] is the object row
        assert_eq!(
            q.ifaces[0].methods[0].params,
            vec![obj_packed],
            "the receiver is params[0]"
        );
        assert!(q.exports.ifaces[0].methods[0].is_async);
        assert_eq!(q.exports, p.exports);
    }

    #[test]
    fn linkage_round_trips_and_validates() {
        // v39: the linkage byte on both row kinds — intrinsic survives
        // encode → decode, and an unknown tag never decodes.
        let mut p = sample();
        let point = p.interner.lookup("Point").unwrap();
        let marker = p.interner.intern("marker");
        p.exports.funcs.push(ExportedFn {
            name: marker,
            params: vec![],
            ret: TY_NIL,
            local: 0,
            scope: None,
            is_async: false,
            host: None,
            type_params: 0,
            gated_origin: false,
            linkage: Linkage::Intrinsic,
        });
        p.exports.types = p.types.types[boot_len() as usize..].to_vec();
        p.exports.scope_blocks.push((7, 0));
        p.exports.type_exports.push(ExportedType {
            name: point,
            local: 0,
            is_generic: false,
            params: Vec::new(),
            scope: None,
            owner: None,
            impls: Vec::new(),
            gated_origin: false,
            linkage: Linkage::Intrinsic,
        });
        p.exports.names = p.interner.clone();
        let q = decode(&encode(&p)).expect("decode");
        assert_eq!(q.exports.funcs[0].linkage, Linkage::Intrinsic);
        assert_eq!(q.exports.type_exports[0].linkage, Linkage::Intrinsic);
        assert!(Linkage::from_tag(3).is_none());
        assert!(Linkage::from_tag(255).is_none());
    }

    #[test]
    fn decode_rejects_out_of_range_export_ids() {
        // a bad binary never reaches the VM: every export id is
        // validated against the tables the binary carries
        let mut p = sample();
        p.exports.funcs.push(ExportedFn {
            name: IdentId(99_999), // not interned in the name table
            params: vec![],
            ret: TY_I32,
            local: 0,
            scope: None,
            is_async: false,
            host: None,
            type_params: 0,
            gated_origin: false,
            linkage: Linkage::Plain,
        });
        assert!(decode(&encode(&p)).is_err(), "name id outside the interner");

        let mut p = sample();
        p.exports.ifaces.push(ExportedIface {
            local: 7, // the trait table carries one row
            name: p.interner.intern("Shape"),
            generics: 0,
            methods: vec![],
        });
        assert!(
            decode(&encode(&p)).is_err(),
            "iface local outside the iface table"
        );
    }

    #[test]
    fn decode_bounds_every_type_export_local() {
        // F41: a type export's `local` names a row inside the carried
        // type block — a malformed row (past the end) refuses at decode;
        // the well-formed control decodes unchanged.
        let mut p = sample();
        let point = p.interner.lookup("Point").unwrap();
        p.exports.types = p.types.types[boot_len() as usize..].to_vec();
        p.exports.scope_blocks.push((7, 0));
        p.exports.type_exports.push(ExportedType {
            name: point,
            local: 3, // the carried block holds exactly one row
            is_generic: false,
            params: Vec::new(),
            scope: None,
            owner: None,
            impls: Vec::new(),
            gated_origin: false,
            linkage: Linkage::Plain,
        });
        // the producer's law: the exports' names ARE the program's
        p.exports.names = p.interner.clone();
        let err = decode(&encode(&p)).expect_err("type export local past the carried types");
        assert!(
            err.contains("bad exported type `Point` (local 3 outside the carried types)"),
            "{err}"
        );

        // the guard: the same row at a lawful local decodes unchanged
        p.exports.type_exports[0].local = 0;
        let q = decode(&encode(&p)).expect("a well-formed export record decodes");
        assert_eq!(q.exports, p.exports);
    }

    #[test]
    fn decode_accepts_a_boot_scoped_alias_export() {
        // `pub type Meters = i64;` exports a transparent alias whose
        // `local` is the shared boot id (8), not a row in the carried
        // block. The scoped row validates through the packed-id door.
        let mut p = sample();
        let meters = p.interner.intern("Meters");
        p.exports.types = p.types.types[boot_len() as usize..].to_vec();
        p.exports.type_exports.push(ExportedType {
            name: meters,
            local: crate::types::TY_I64,
            is_generic: false,
            params: Vec::new(),
            scope: Some(crate::id::BOOT_SCOPE),
            owner: None,
            impls: Vec::new(),
            gated_origin: false,
            linkage: Linkage::Plain,
        });
        p.exports.names = p.interner.clone();
        let q = decode(&encode(&p)).expect("a boot-scoped alias is a lawful type export");
        assert_eq!(q.exports, p.exports);
    }

    fn boot_len() -> u32 {
        TypeTable::boot().types.len() as u32
    }
}
