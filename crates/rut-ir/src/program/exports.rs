use super::code::IfaceMethod;
use crate::sym::{IdentId, Name};
use crate::types::TypeId;

/// The declaration's linkage as it rides an export row. `Plain` is
/// an ordinary source declaration; `Host` is the embedder's linkage
/// (`host.is_some()` still marks the registration row); `Intrinsic` is
/// the engine's — the declaring package implements it and the consumer
/// lowers the call site from this flag.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Linkage {
    Plain,
    Host,
    Intrinsic,
}

/// One exported function in a module's exports: the usable name, its
/// signature, and its module-local id. Names are session
/// [`Name`]s — one interner interned the session, so the exports
/// cross modules intact.
#[derive(Clone, Debug, PartialEq)]
pub struct ExportedFn {
    /// the usable leaf name
    pub name: Name,
    /// the module's segments the row lives under, root first (empty = the
    /// package root)
    pub module: Box<[Box<str>]>,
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
    /// the row's registration name (`<scope>::<name>`, the embedder's
    /// registration KEY, plain text) — decl/native modules only.
    /// The compiler derives the minted row family's host ids from it,
    /// so the embedder's `register_async!` names stay the one source
    /// of truth. `None` on ordinary fn exports.
    pub host: Option<Box<str>>,
    /// the row's declared TYPE parameters (`pub host fn f<T>()`) —
    /// the compiler's own lane: the call spelling validates their
    /// count and the argv leads with one linked type id per parameter,
    /// so the wire `params` stay concrete (the crossing set). Zero on
    /// every value-only row.
    pub type_params: u32,
    /// the row's CAPABILITY — the manifest-gated surface it belongs to
    /// (`"reflect"`), laid by the declaring side; the importing unit
    /// binds the row only when its OWN manifest declares it (a
    /// re-export is the declared door, whatever spelling imports it).
    /// `None` on every ordinary row.
    pub gated: Option<&'static str>,
    /// the declaration's linkage (v39) — `Intrinsic` marks the engine's
    /// bodyless export rows; the consumer lowers them from the table.
    pub linkage: Linkage,
}

/// One exported constant in a module's exports — core's `math::PI` and
/// friends. `bits` is the raw scalar payload (f64 bits, i64 bits, …) the
/// using module materializes with `ConstRaw`.
#[derive(Clone, Debug, PartialEq)]
pub struct ExportedConst {
    pub name: Name,
    /// the module's segments the row lives under, root first (empty = the
    /// package root)
    pub module: Box<[Box<str>]>,
    pub ty: TypeId,
    pub bits: u64,
}

/// One exported type: its usable name and module-local id.
#[derive(Clone, Debug, PartialEq)]
pub struct ExportedType {
    pub name: Name,
    /// the module's segments the row lives under, root first (empty = the
    /// package root)
    pub module: Box<[Box<str>]>,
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
    pub params: Vec<Name>,
    /// the id's scope: `None` — the exporter's own scope (ordinary rows);
    /// `Some(s)` — an explicit one. A transparent alias to a BOOT type
    /// (`pub type Meters = i64;`) points at the shared boot
    /// table: its id needs no rebase, so the row spells scope 0. A
    /// `pub use` re-export row spells the DECLARING unit's scope.
    pub scope: Option<crate::id::ScopeId>,
    /// the DECLARING package's mount key for a GENERIC row (the owner
    /// an instantiation request routes to): `None` — the exporter owns
    /// it (ordinary rows); `Some(spec)` — a `pub use` re-export row
    /// names the unit that compiled the template, never the
    /// re-exporter.
    pub owner: Option<Box<str>>,
    /// the head's crossable declared impl rows: interface-object TypeIds
    /// (the stated contract — the consumer proves nothing structurally)
    pub impls: Vec<TypeId>,
    /// the row's CAPABILITY — the manifest-gated surface it belongs to
    /// (`"reflect"`), laid by the declaring side; the importing unit
    /// binds the row only when its OWN manifest declares it. (The same
    /// law [`ExportedFn`]'s `gated` spells.) `None` on every ordinary
    /// row.
    pub gated: Option<&'static str>,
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
    pub name: Name,
    /// the base trait's IdentId (session-global)
    pub base: IdentId,
    /// the applied type arguments (placeholder rows for a generic trait's
    /// declaration descriptor; empty for a non-generic declaration)
    pub args: Vec<TypeId>,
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
    pub name: Name,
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
    pub generics: Vec<Name>,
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
    pub name: Name,
    /// the module's segments the row lives under, root first (empty = the
    /// package root)
    pub module: Box<[Box<str>]>,
    /// the generic parameters, in declaration order
    pub params: Vec<Name>,
    /// argument types, placeholder rows spelled
    pub args: Vec<TypeId>,
    pub ret: TypeId,
    /// the DECLARING package's mount key for a `pub use` re-export row
    /// (the owner an instantiation request routes to): `None` — the
    /// exporter owns the body (ordinary rows); `Some(spec)` — the
    /// re-exporter names the unit that compiled the template.
    pub owner: Option<Box<str>>,
    /// the row's CAPABILITY — the manifest-gated surface it belongs to
    /// (`"reflect"`), laid by the declaring side; the importing unit
    /// binds the row only when its OWN manifest declares it. (The same
    /// law [`ExportedFn`]'s `gated` spells.) `None` on every ordinary
    /// row.
    pub gated: Option<&'static str>,
}

/// The exports a module publishes — its export record: the exported
/// rows and the carried type descriptors a using module binds against.
/// Names are [`Name`]s — one session interned them, so the same
/// spelling has the same id in every unit of the session (including
/// the names inside the carried [`crate::types::RutType`] descriptors) and
/// exports cross modules without a lookup context.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ModuleExports {
    pub funcs: Vec<ExportedFn>,
    /// exported constants (a lib's `pub const` literal rows — core's
    /// `math`; host surfaces carry none)
    pub consts: Vec<ExportedConst>,
    /// the exporter's non-boot type blocks, verbatim — one
    /// `(scope, rows)` pair per carried scope; ids inside are packed
    /// with the exporter's scope (the v41 id law: the exports carry
    /// blocks, not offsets — scope 0 is the shared boot table and is
    /// never carried)
    pub type_blocks: Vec<(crate::id::ScopeId, Vec<crate::types::RutType>)>,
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
