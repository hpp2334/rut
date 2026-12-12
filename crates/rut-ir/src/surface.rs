//! The module-surface vocabulary — what a module publishes: exported
//! fns, consts, type descriptors, trait decls, inherent methods, and
//! the generic-body templates ([`Surface`]).

use crate::program::IfaceMethod;
use crate::sym::{IdentId, Interner};
use crate::types::TypeId;

/// The declaration's linkage as it crosses a surface (v39). `Plain` is
/// an ordinary source declaration; `Host` is the embedder's linkage
/// (`host.is_some()` still marks the registration row); `Intrinsic` is
/// the engine's — the declaring package implements it and the consumer
/// lowers the call site from this flag.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SurfaceLinkage {
    Plain = 0,
    Host = 1,
    Intrinsic = 2,
}

impl SurfaceLinkage {
    /// The wire byte's meaning; a bad tag is a decode error.
    pub fn from_tag(t: u8) -> Option<SurfaceLinkage> {
        match t {
            0 => Some(SurfaceLinkage::Plain),
            1 => Some(SurfaceLinkage::Host),
            2 => Some(SurfaceLinkage::Intrinsic),
            _ => None,
        }
    }
}

/// One exported function in a module's surface: the usable name, its
/// signature, and its module-local id. Names are
/// [`IdentId`]s into the surface's own [`Surface::names`] interner — a
/// surface is self-contained and crosses modules intact.
#[derive(Clone, Debug, PartialEq)]
pub struct SurfaceFn {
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
    /// [`Interner`] id into THIS surface) — decl/native modules only.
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
    /// bodyless surface rows; the consumer lowers them from the table.
    pub linkage: SurfaceLinkage,
}

/// One exported constant in a module's surface — core's `math::PI` and
/// friends. `bits` is the raw scalar payload (f64 bits, i64 bits, …) the
/// using module materializes with `ConstRaw`.
#[derive(Clone, Debug, PartialEq)]
pub struct SurfaceConst {
    pub name: IdentId,
    pub ty: TypeId,
    pub bits: u64,
}

/// One exported type: its usable name and module-local id.
#[derive(Clone, Debug, PartialEq)]
pub struct SurfaceType {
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
    /// surface (`core::reflect`) — the same origin law [`SurfaceFn`]'s
    /// `gated_origin` spells; the importing unit binds the row only
    /// when its OWN manifest declares the capability.
    pub gated_origin: bool,
    /// the declaration's linkage (v39) — a type's members inherit it;
    /// `Intrinsic` types carry the engine's private hidden slot.
    pub linkage: SurfaceLinkage,
}

/// One exported trait declaration (trait impls may live in
/// any module, so every module publishes the ifaces it declares): the
/// name, its generic parameter count, and the resolved method signatures.
/// `local` is the trait's index in the exporter's own trait table — the
/// key `TyKind::IfaceObj` ids inside carried type descriptors resolve
/// under.
#[derive(Clone, Debug, PartialEq)]
pub struct SurfaceIface {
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

/// One exported struct's inherent method surface (the linkable-classes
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
pub struct SurfaceInherent {
    /// the struct's type id, packed in the exporter's table
    pub target: TypeId,
    /// the methods: the full signature (receiver included when the
    /// member bears `self`), return, fn local
    pub methods: Vec<SurfaceMethod>,
}

/// One inherent method row of [`SurfaceInherent`].
#[derive(Clone, Debug, PartialEq)]
pub struct SurfaceMethod {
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

/// The marker wire codes of [`SurfaceMethod::marker`].
pub const MARKER_NONE: u8 = 0;
pub const MARKER_DISPOSAL: u8 = 1;

/// One exported GENERIC function (`pub fn decode_json<T>(..)`): the
/// usable name, its generic parameters in order, and the
/// placeholder-spelled signature (params/ret carry the `#<param>`
/// rows). A generic fn's body exists per argument list only — the
/// consumer mints the mirror instantiation and requests the body from
/// the owner, exactly like a generic struct's methods.
#[derive(Clone, Debug, PartialEq)]
pub struct SurfaceGenericFn {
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
    /// surface (`core::reflect`) — the same origin law [`SurfaceFn`]'s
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

/// The usable surface a module publishes.
/// Names are [`IdentId`]s into the surface's own [`Surface::names`]
/// interner — including the names inside the carried
/// [`RutType`](crate::types::RutType) descriptors — so a surface crosses
/// modules without a lookup context.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Surface {
    /// the name context for every name in this surface (including
    /// `types`' descriptors); starts with the well-known table
    pub names: Interner,
    pub funcs: Vec<SurfaceFn>,
    /// exported constants (a lib's `pub const` literal rows — core's
    /// `math`; host surfaces carry none)
    pub consts: Vec<SurfaceConst>,
    /// the exporter's non-boot type descriptors, verbatim; ids inside are
    /// packed with the exporter's scope
    pub types: Vec<crate::types::RutType>,
    /// scope -> local offset inside `types` for each block it carries
    pub scope_blocks: Vec<(crate::id::ScopeId, u32)>,
    /// exported (pub) type names
    pub type_exports: Vec<SurfaceType>,
    /// exported GENERIC fns (the linkable-classes phase): names +
    /// placeholder signatures — the bodies ride the owner-side request
    /// machinery
    pub fn_generics: Vec<SurfaceGenericFn>,
    /// declared trait declarations (non-generic)
    pub ifaces: Vec<SurfaceIface>,
    /// inherent method surfaces (the linkable-classes phase): one row
    /// per struct with methods — populated since the phase that retired
    /// source-inlining
    pub inherents: Vec<SurfaceInherent>,
}
