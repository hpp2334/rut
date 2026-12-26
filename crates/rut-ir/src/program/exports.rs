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
/// signature, and its function id. Names are session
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
    /// the fn's id — final at its mint, the program's own
    pub fid: u32,
    /// `host async fn` — the host future lane: the importing call site
    /// compiles to `Op::Call` of the row's `__start` thunk plus
    /// `Op::HostFuture`, a future born running over the host state
    /// cell the `__start` answer boxed (the row family
    /// `{host}__start`/`__yield`/`__take`/`__cancel` — the embedder
    /// registers it). Only decl/native modules set it (host rows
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

/// One exported type: its usable name and its type id.
#[derive(Clone, Debug, PartialEq)]
pub struct ExportedType {
    pub name: Name,
    /// the module's segments the row lives under, root first (empty = the
    /// package root)
    pub module: Box<[Box<str>]>,
    /// the type's id — final at its mint, the program's own
    pub ty: TypeId,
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
    /// `Intrinsic` types carry the engine's private hidden slot
    /// (`StackTrace`, `Weak`, `DisposalContext` — `Future` is the
    /// engine's own type kind and carries none).
    pub linkage: Linkage,
}

/// One exported trait declaration (trait impls may live in
/// any module, so every module publishes the ifaces it declares): the
/// name, its generic parameter count, and the resolved method signatures.
/// `iface_id` is the trait's descriptor id — the key `TyKind::IfaceObj`
/// ids inside carried type descriptors resolve under.
#[derive(Clone, Debug, PartialEq)]
pub struct ExportedIface {
    /// the trait's descriptor id — final at its mint, the program's own
    pub iface_id: u32,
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
/// phase): `(struct row → method name → fn id + signature)`. The
/// struct row is the exporter's type row — a plain struct's own
/// row, a generic struct's TEMPLATE row (signatures spell the
/// `#<param>` placeholder rows; the consumer substitutes per
/// instantiation and REQUESTS the bodies from the owner). Struct
/// methods (no receiver) and instance methods ride the same row list;
/// `params` IS the full signature — a receiver member's `params[0]` IS
/// the receiver (the struct's self row: the struct's own row, or the
/// `#Self` placeholder for a generic).
#[derive(Clone, Debug, PartialEq)]
pub struct ExportedInherent {
    /// the struct's type id
    pub target: TypeId,
    /// the methods: the full signature (receiver included when the
    /// member bears `self`), return, fn id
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
    /// the method's fn id (a plain struct: the one compiled body; a
    /// generic struct: zero — bodies are per instantiation and ride the
    /// request machinery)
    pub fid: u32,
    /// a generic method's own type parameters (`store.source<T>`) —
    /// the call site substitutes and the bodies ride the request
    /// machinery; empty for plain methods
    pub generics: Vec<Name>,
    /// an `async function` member — the importing compiler's call
    /// mints a cold future over the member's body (the parked-stack
    /// law's call shape; the parked-stack law made async methods
    /// legal, and their call sites cross through this flag)
    pub is_async: bool,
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
    /// the DECLARING module's segments in the owner package (a re-export
    /// row's [`module`](Self::module) names the re-exporting file; this
    /// stays the declaration's own module for the owner's lookup)
    pub decl_module: Box<[Box<str>]>,
    /// the generic parameters, in declaration order
    pub params: Vec<Name>,
    /// argument types, placeholder rows spelled
    pub args: Vec<TypeId>,
    pub ret: TypeId,
    /// the engine's own generic rows (`intrinsic`, the launcher's
    /// `completer`) — the importing compiler lowers the call from its
    /// table, never a mirror instantiation
    pub is_intrinsic: bool,
    /// a generic `export async function` — the importing compiler's
    /// call mints a cold future over the mirror instantiation (the
    /// parked-stack law's call shape)
    pub is_async: bool,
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
/// rows a using module binds against. Names are [`Name`]s — one
/// session interned them, so the same spelling has the same id in
/// every unit of the session (including the names inside the carried
/// [`crate::types::RutType`] descriptors) and exports cross modules
/// without a lookup context. Every row names FINAL ids.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ModuleExports {
    pub funcs: Vec<ExportedFn>,
    /// exported constants (a lib's `pub const` literal rows — core's
    /// `math`; host surfaces carry none)
    pub consts: Vec<ExportedConst>,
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
    /// the surface's namespace re-exports (`export * as x from "…"`) —
    /// name, the declaring package, the target module's key path
    /// there, the re-exporting module's key path here, and the
    /// capability key when the target module is one
    pub namespaces: Vec<ExportedNamespace>,
}

/// One namespace re-export row of a module's exports: `name` binds the
/// target module's surface; `origin` names the DECLARING package, `at`
/// is the re-exporting module's key path in THIS package (`[]` = the
/// root).
#[derive(Clone, Debug, PartialEq)]
pub struct ExportedNamespace {
    pub name: IdentId,
    /// the DECLARING package's key text
    pub origin: Box<str>,
    /// the target module's key path in `origin`
    pub module: Box<[Box<str>]>,
    /// the re-exporting module's key path in THIS package (`[]` = the
    /// root)
    pub at: Box<[Box<str>]>,
    /// the capability key when the target module is one
    pub gated: Option<&'static str>,
}
