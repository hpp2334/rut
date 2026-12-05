//! Resolve + collect over the flat arena: module symbols,
//! the type table, ifaces & impls (the requires-graph shape lives here),
//! visibility. Body compilation (fused typecheck + codegen — see lir.rs)
//! runs over what this pass collects. Errors are Diags; a module with any
//! diag stops before emit.

use rut_ast::*;
use rut_core::binary::{ConstVal, FuncCode, IfaceDesc};
use rut_core::types::*;
use rut_core::{sym, Interner};
use rut_lexer::diag::Diag;
use rut_lexer::span::Span;
use rut_lexer::token::{FloatSuffix, IntSuffix};

pub(crate) mod collect;
mod externs;
mod impls;
mod inst;
mod members;
mod resolve;

pub(crate) use impls::MemberSrc;

// ---- row aliases: the recurring ledger shapes, named once ----

/// A let-decl ledger row: `(name, declared ty, init, visibility)`.
pub type ModuleConstRow = (IdentId, Option<TyRef>, ExprRef, Vis);
/// A data-decl field row: `(name, ty, default expr, visibility)`.
pub type FieldRow = (IdentId, TypeId, Option<ExprRef>, Option<Vis>);
/// A lambda's resolved signature: `(generic params, ret, named params)`.
pub type LambdaSig = (Vec<TypeId>, TypeId, Vec<(IdentId, TypeId)>);
/// An extern enum row: the minted ty plus `(variant name, discriminant)`.
pub type ExternEnumRow = (TypeId, Vec<(IdentId, i64)>);
/// A seed impl row: `(trait text, target ty, method names, assoc-fn names)`.
pub type SeedImplRow = (String, TypeId, Vec<(String, u32)>, Vec<(String, u32)>);
/// An inherent-method lookup hit: `(fn row, param list offset, params)`.
pub type InherentRow = (usize, usize, Vec<(IdentId, TypeId)>);
/// A signature-resolution memo key: the annotation node, its
/// substitution env, the `Self` binding, and the module it resolves
/// in. An annotation that names none of the env's idents is
/// ENV-INDEPENDENT — its key carries the EMPTY env, so a read under a
/// partial substitution and a read under the completed one are ONE
/// question. See [`Ctx::resolve_sig_ty`].
pub type SigKey = (
    rut_ast::AnyHandle,
    Vec<(IdentId, TypeId)>,
    Option<TypeId>,
    String,
);

// ---- the per-file binding law ----

/// The ambient site key: the wildcard "file" the name prelude's
/// ambient rows bind under (the prelude is exactly the primitive
/// items by kind). Every module resolves through it — the accessors fall back
/// to it after the per-file key misses — while a use binding never
/// collides with it (a real mod path is never this text). Public
/// because the driver's binding passes spell it at the ambient
/// inserts.
pub const AMBIENT_SITE: &str = "\0ambient";

// ---- decl indices ----

#[derive(Clone, Debug)]
pub struct EnumDecl {
    pub ty: TypeId,
    /// member name → index
    pub members: Vec<IdentId>,
    /// the `enum` item's slot — the declaration's module is read off
    /// its span (file modules, phase 3)
    pub node: ItemRef,
    /// the declared visibility — the crossing predicate's input
    pub vis: Vis,
}

#[derive(Clone, Debug)]
pub struct DataDecl {
    pub ty: TypeId,
    /// the declaration's AST slot — re-read to instantiate generics
    pub node: ItemRef,
    /// (name, ty, initializer, member vis — None = the module-private
    /// default; checked when modules load, M2) in decl order
    pub fields: Vec<FieldRow>,
    /// body methods (name → MethodDecl node)
    pub methods: Vec<(IdentId, Handle<MethodDeclNode>)>,
    pub generics: Vec<IdentId>,
    /// The type head's admission bounds
    /// (`struct Pair<K requires i8 | … | bytes, V>`); checked at every
    /// `mk_data_inst`. Empty without bounds.
    pub requires: Vec<(IdentId, TyRef)>,
    /// the head's declared interface-object rows, resolved (template rows
    /// carry `#<param>` leaves for a generic type)
    pub impls: Vec<TypeId>,
    /// the subset whose interface and required members are fully `pub`
    /// (the surface-exportable rows)
    pub impls_cross: Vec<TypeId>,
    /// the head's impl list as written — resolved in pass 2, when every
    /// interface name and signature is in scope
    pub(crate) impl_nodes: Vec<TyRef>,
    /// the positional one-field decl (`struct JsonI64(i64);`): the flag
    /// that arms the call construction `JsonI64(64)` — the spelled
    /// constructor. A braced struct never gets one (the seal holds).
    pub newtype: bool,
    /// the declared visibility — the crossing predicate's input
    pub vis: Vis,
}

#[derive(Clone, Debug)]
pub struct IfaceDeclInfo {
    pub id: u32,
    pub node: ItemRef,
    /// generic parameters (`trait Foo<T>`) — empty for non-generic ones
    pub generics: Vec<IdentId>,
    /// the declared visibility — the crossing predicate's input
    pub vis: Vis,
}

/// What a validated type alias resolves to. A single target
/// binds the target's `TypeId`; a union alias is bound-only and never
/// becomes a value type. `Pending` marks an alias
/// mid-validation — re-entering it is a cycle.
#[derive(Clone, Copy, Debug)]
pub enum AliasTarget {
    Ty(TypeId),
    Union,
    Pending,
    Error,
}

/// `type X = A;` / `type X = A | B;` — declared in pass 1a,
/// target validated in pass 1b. Aliases are non-generic: one name, one
/// decl (the row form is repealed).
#[derive(Clone, Debug)]
pub struct AliasDecl {
    pub name: IdentId,
    pub node: ItemRef,
    /// the target as written
    pub target: TyRef,
    pub resolved: Option<AliasTarget>,
    /// the declared visibility — the crossing predicate's input
    pub vis: Vis,
}

/// A generic type bound from a used module's surface: the declaring
/// package owns every instantiation of it. The consumer holds the
/// TEMPLATE (its field descriptors, with `#<param>` placeholder leaves)
/// so it can lay a concrete instantiation out — the bodies compile in
/// the owner, which the consumer's instantiation requests name.
#[derive(Clone, Debug)]
pub struct ExternGeneric {
    /// the declaring pkg's spec
    pub owner: String,
    /// the generic parameters, in declaration order
    pub params: Vec<IdentId>,
    /// the template row's id in THIS module's table (registered from the
    /// exporter's surface block; its field descriptors carry the
    /// `#<param>` placeholder leaves)
    pub template: TypeId,
    /// the positional one-field decl — the call construction's flag,
    /// crossed on the surface row (a fact about the nominal struct)
    pub newtype: bool,
}

/// One consumer request routed to a declaring package's compile: an
/// instantiation (`decl<args>`) a consumer's code used, addressed to the
/// pkg that owns the bodies. The graph resolves requests after the walk
/// (canonical, sorted order): a source owner is recompiled with the
/// seeds; a packaged owner's binary must already carry the row.
#[derive(Clone, Debug)]
pub struct InstRequest {
    pub owner: String,
    /// the declaration's name, as the consumer spells it
    pub decl: IdentId,
    /// the concrete arguments, in the consumer's type space
    pub args: Vec<TypeId>,
    /// the methods whose mirrors this request exists for (the
    /// linkable-structs phase): an instantiation IS its bodies, but a
    /// body only compiles when some call site needs it — the owner
    /// seeds exactly the mirrored methods at the requested
    /// instantiation, never the whole method set (a body may only
    /// typecheck at some instantiations)
    pub methods: Vec<IdentId>,
    /// a GENERIC FN seed (the linkable-structs phase): `decl` names a
    /// fn, not a type, and `args` are the fn's type arguments — the
    /// owner queues the fn's monomorphized body
    pub is_fn: bool,
}

/// One capture of a lambda or a desugared `for..of` emit closure:
/// the binding's `(name, value type, is_const)`, plus the capture law's
/// by-cell marker — `cell` is `Some(record type)` for a PROMOTED
/// binding, in which case the closure's parameter carries the shared
/// one-field cell's handle and the body reads/writes through it; the
/// FuncCode param list spells the CELL type (so `MakeClosure` retains
/// the cell), while `ty` stays the value type the body is typed
/// against. `origins` is the captured binding's origin set (origin
/// counting): an interface-typed capture whose source local pins
/// concrete origins carries them into the closure body, so the body's
/// boxed passes re-bind through the same proof the enclosing frame
/// had (the write slot is at most a pair — empty = untracked).
#[derive(Clone, Debug)]
pub struct Capture {
    pub name: IdentId,
    pub ty: TypeId,
    pub is_const: bool,
    pub cell: Option<TypeId>,
    pub origins: Vec<TypeId>,
}

/// One `[iterable]` for-of emit closure's signature: the element type,
/// its captures, the loop var's shared cell (when captured), the
/// header's `const` flag, and the destructure pattern (the full name
/// list, first name included).
pub type ForOfSig = (
    TypeId,
    Vec<Capture>,
    Option<TypeId>,
    bool,
    Option<Vec<rut_ast::Name>>,
);

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum FnKey {
    Free(IdentId),
    Method {
        data: IdentId,
        name: IdentId,
    },
    /// one lambda AST node (its enclosing fn is non-generic in this build,
    /// so one instantiation per node)
    Lambda(Handle<LambdaNode>),
    /// one `async { }` block AST node (v20): the mint plan (captures +
    /// answer type) rides `ctx.async_block_sigs`; unit-local like a
    /// lambda — no ledger row
    AsyncBlock(Handle<AsyncBlockNode>),
    /// the emit closure of a desugared `for (v of xs)` over the
    /// `iterate` protocol: `body` with `v: E` bound;
    /// `break` → `return false`, `continue` → `return true`
    ForOfEmit {
        body: Handle<BlockNode>,
        var: IdentId,
    },
    /// An engine-backed thunk: a bodyless FuncCode whose
    /// `host_id` names the embedder's registered body — the sleep
    /// future's `Future::yield`. The VM joins it like any host fn.
    HostThunk(IdentId),
}

/// The engine-minted async machinery of one compiled async fn.
#[derive(Clone, Copy, Debug)]
pub struct AsyncLayout {
    /// the hidden frame type (locals are its cell-backed fields)
    pub frame_ty: TypeId,
    /// the checkpoint enum (`s0` + one member per await)
    pub ckpt_ty: TypeId,
    /// the `Future<ret>` instantiation the frame implements
    pub fut_inst: u32,
    /// the yield's vtable slot under that instantiation
    pub yield_slot: u32,
}

/// An `async { }` block's mint plan (v20): the captures (the block
/// frame's value fields, in first-reference order — read by value at
/// the mint, per the capture law), the answer type `T` (the future's
/// `Future<T>`), and the body handle the weave reads. `infer` marks the
/// first weave's inference pass.
#[derive(Clone, Debug)]
pub struct AsyncBlockSig {
    pub body: Handle<BlockNode>,
    pub caps: Vec<(IdentId, TypeId)>,
    pub ret: TypeId,
    pub infer: bool,
}

/// A monomorphization instantiation: fn key + generic substitution.
/// `iface_origins` specializes trait-typed parameters per concrete
/// argument (a trait parameter IS an implicit generic bound):
/// one clone of the fn per distinct origin list, each body statically
/// binding calls on those parameters.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub struct Inst {
    pub key: FnKey,
    /// generic param → concrete type
    pub subst: Vec<(IdentId, TypeId)>,
    /// concrete origins for the fn's trait-obj parameters, in order
    pub iface_origins: Vec<TypeId>,
}

// ---- file modules: the resolution inputs (phase 3) ----

/// One file module's scope in the package's module tree. `""` is the
/// pkg root (its `mod.rut`); every mounted child carries the parent
/// path it nests under and the `mod NAME;` edges it declares. A flat
/// package carries no scopes at all — every lookup degrades to the
/// flat behavior (the fast path stays flat).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ModScope {
    /// the parent mod path (`""` for the root itself)
    pub parent: String,
    /// `mod NAME;` edges declared by this file: the child's name →
    /// (its mod path, the edge's visibility)
    pub children: std::collections::BTreeMap<String, (String, Vis)>,
}

/// The module inputs one compilation resolves against: the concatenated
/// text's file layout (byte range → mod path) and the scope tree the
/// loader mounted. The driver assembles it from the pkg's mounted
/// module set; the Ctx reads it for every mod-aware lookup.
#[derive(Clone, Debug, Default)]
pub struct ModInputs {
    /// `(byte offset where the file's text starts, its mod path)` —
    /// ascending; the root starts at 0. A declaration's module is read
    /// off its span: the offset falls in exactly one file's range.
    pub files: Vec<(u32, String)>,
    /// one scope per mounted file, keyed by mod path (the root's `""`
    /// row is present only when children exist)
    pub scopes: std::collections::BTreeMap<String, ModScope>,
    /// the mounted file's ROOT-RELATIVE path per mod path — the record
    /// the loader lane laid down where it mounted the file (`imp.rut`,
    /// `m/a/b.rut`, `imp/mod.rut`). `None`/absent = the lane kept no
    /// record, so [`ModInputs::display`] answers the bare law.
    pub mod_files: std::collections::BTreeMap<String, Option<String>>,
}

impl ModInputs {
    /// A flat package's inputs: no files, no scopes — every
    /// module-aware lookup answers the root module `""`.
    pub fn flat() -> ModInputs {
        ModInputs::default()
    }

    /// True when the compilation has no module structure — every decl
    /// lives in the root module and resolution takes today's flat path.
    pub fn is_flat(&self) -> bool {
        self.scopes.is_empty()
    }

    /// The file module a byte offset belongs to: the last file whose
    /// range contains it (an offset past the last mod row
    /// attributes to the root — the driver lays a `""` sentinel row
    /// there). No layout = the flat root.
    pub fn file_of(&self, offset: u32) -> &str {
        match self.files.binary_search_by_key(&offset, |(s, _)| *s) {
            Ok(i) => self.files[i].1.as_str(),
            Err(0) => "",
            Err(i) => self.files[i - 1].1.as_str(),
        }
    }

    /// The declaring file's display path: the record the loader laid
    /// down for this mod path when it has one, else the bare law
    /// ([`display`]).
    pub fn display(&self, path: &str) -> String {
        display(path, self.mod_files.get(path).and_then(Option::as_deref))
    }
}

/// THE DISPLAY-PATH LAW — one home for every diagnostic that names a
/// module's file: the path RELATIVE TO THE PACKAGE'S ROOT-FILE
/// DIRECTORY (`imp.rut`, `m/a/b.rut`, `imp/mod.rut`). A lane that
/// mounted the file hands its record in (`file`); the bare law is the
/// directory-form guess (`""` → `mod.rut`, `p` → `p/mod.rut`) for the
/// lanes that keep none.
pub fn display(path: &str, file: Option<&str>) -> String {
    match file {
        Some(f) => f.to_string(),
        None if path.is_empty() => "mod.rut".to_string(),
        None => format!("{path}/mod.rut"),
    }
}

/// Segment-aware subtree test: is `from` `anc` itself or one of its
/// descendants? Plain `starts_with` would read `ab` under `a`.
pub(crate) fn under(from: &str, anc: &str) -> bool {
    if anc.is_empty() {
        return true;
    }
    from == anc || from.starts_with(&format!("{anc}/"))
}

/// The visibility predicate, free-standing (the driver's own-package
/// use validation rides the same law the checker enforces at use
/// sites): may `from` see a decl declared in `def_mod` with
/// visibility `vis`? Paths are pkg-relative, `""` is the root. `Pub`
/// and `Pkg` pass within the package by construction (`pub` alone
/// crosses packages — the use-binding gate checks that separately);
/// `Super` reaches the parent module's subtree; `Self_` reaches the
/// declaring module and its descendants.
pub fn vis_crosses(from: &str, def_mod: &str, vis: Vis) -> bool {
    match vis {
        Vis::Pub | Vis::Pkg => true,
        Vis::Super => under(from, parent_of(def_mod)),
        Vis::Self_ => under(from, def_mod),
    }
}

/// A mod path's parent (`"a/b"` → `"a"`, `""`/`"a"` → `""`).
pub fn parent_of(path: &str) -> &str {
    match path.rsplit_once('/') {
        Some((p, _)) => p,
        None => "",
    }
}

/// A child's full mod path (`""` + `layout` → `"layout"`,
/// `"layout"` + `grid` → `"layout/grid"`).
pub fn child_path(parent: &str, name: &str) -> String {
    if parent.is_empty() {
        name.to_string()
    } else {
        format!("{parent}/{name}")
    }
}

/// One scope row per mounted child path, each edge implied by its
/// path — the tree a mounted package or a mod-path-keyed file table
/// spells. The root path `""` contributes no edge (a root has no
/// parent segment to hang one on); an empty iterator is the flat
/// tree, where every module-aware lookup answers the root module.
pub fn mod_tree_from<'a>(children: impl Iterator<Item = (&'a str, Vis)>) -> ModInputs {
    let mut inputs = ModInputs::default();
    for (path, vis) in children {
        if path.is_empty() {
            continue; // the root's own row — no edge implies it
        }
        let (parent, name) = match path.rsplit_once('/') {
            Some((p, n)) => (p.to_string(), n.to_string()),
            None => (String::new(), path.to_string()),
        };
        inputs
            .scopes
            .entry(parent.clone())
            .or_default()
            .children
            .insert(name, (path.to_string(), vis));
        inputs.scopes.entry(path.to_string()).or_default().parent = parent;
    }
    inputs
}

/// `head` must be a `mod` child of the module `from` or of one of its
/// ancestors, nearest scope first; else the package's own name names
/// the root — never in a flat tree, never for an empty `own_pkg`.
/// Answers the child's mod path.
pub fn mod_head(tree: &ModInputs, own_pkg: &str, from: &str, head: &str) -> Option<String> {
    let mut cur = from.to_string();
    while let Some(scope) = tree.scopes.get(&cur) {
        if let Some((path, _vis)) = scope.children.get(head) {
            return Some(path.clone());
        }
        if scope.parent == cur {
            break;
        }
        cur = scope.parent.clone();
    }
    // the own-package head: the root module (a flat tree has no
    // children, so this only fires where it can mean something —
    // and never in a flat tree, where `pkg.name` was never a legal
    // spelling)
    if !tree.is_flat() && !own_pkg.is_empty() && head == own_pkg {
        return Some(String::new());
    }
    None
}

/// Each of `segs` must be a declared `mod` child of the module the
/// previous segment resolved to. `Err` carries the first failing
/// index and the path walked.
pub fn mod_walk(tree: &ModInputs, start: &str, segs: &[&str]) -> Result<String, (usize, String)> {
    let mut cur = start.to_string();
    for (i, seg) in segs.iter().enumerate() {
        let Some(scope) = tree.scopes.get(&cur) else {
            return Err((i, cur));
        };
        match scope.children.get(*seg) {
            Some((path, _vis)) => cur = path.clone(),
            None => return Err((i, cur)),
        }
    }
    Ok(cur)
}

/// Why a cross-package walk refused an edge — the diagnostic's fork.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PubMiss {
    /// the walked module has no such child
    NotModule,
    /// the child is there but not `pub`
    NotPub,
}

/// The cross-package use walk: as [`mod_walk`], and every edge must
/// be `pub`.
pub fn mod_walk_pub(
    tree: &ModInputs,
    start: &str,
    segs: &[&str],
) -> Result<String, (usize, PubMiss)> {
    let mut cur = start.to_string();
    for (i, seg) in segs.iter().enumerate() {
        let Some(scope) = tree.scopes.get(&cur) else {
            return Err((i, PubMiss::NotModule));
        };
        match scope.children.get(*seg) {
            Some((path, vis)) if *vis == Vis::Pub => cur = path.clone(),
            Some(_) => return Err((i, PubMiss::NotPub)),
            None => return Err((i, PubMiss::NotModule)),
        }
    }
    Ok(cur)
}

/// Where a re-export walk landed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReexportEdge {
    /// the name is a declaration of this module — no further edge
    Declaring(String),
    /// the path leaves the package at this head (a dependency's name):
    /// nothing follows a path across a package boundary
    Foreign(String),
    /// the walk revisited a `(module, name)` — the module chain it
    /// walked, start through the revisited module
    Cycle(Vec<String>),
}

/// The edge walk (law 5): from the walked module `from`, follow
/// `name`'s re-export rows to the DECLARING module — transitively,
/// with a seen-set — or stop at a cycle. `row(module, name)` answers
/// the full re-exported path a `pub use` row spells (`use a::b::{ c }`
/// → `[a, b, c]`); `None` means the name is not a re-export of that
/// module, so it is a declaration there. The one home: the compiler's
/// own lane and the LSP's scope doors carry their rows into THIS walk
/// (never a second spelling). Paths resolve through the same
/// [`mod_head`]/[`mod_walk`] laws every qualified path reads.
pub fn reexport_edge(
    tree: &ModInputs,
    own_pkg: &str,
    row: impl Fn(&str, &str) -> Option<Vec<String>>,
    from: &str,
    name: &str,
) -> ReexportEdge {
    let mut cur_mod = from.to_string();
    let mut cur_name = name.to_string();
    let mut seen: Vec<(String, String)> = Vec::new();
    let mut chain: Vec<String> = Vec::new();
    loop {
        if seen.iter().any(|(m, n)| *m == cur_mod && *n == cur_name) {
            chain.push(cur_mod);
            return ReexportEdge::Cycle(chain);
        }
        seen.push((cur_mod.clone(), cur_name.clone()));
        let Some(path) = row(&cur_mod, &cur_name) else {
            return ReexportEdge::Declaring(cur_mod);
        };
        let Some((head, rest)) = path.split_first() else {
            return ReexportEdge::Declaring(cur_mod);
        };
        let Some(mut at) = mod_head(tree, own_pkg, &cur_mod, head) else {
            return ReexportEdge::Foreign(head.clone());
        };
        let Some((leaf, interior)) = rest.split_last() else {
            // a path that names only a module: the module itself
            return ReexportEdge::Declaring(at);
        };
        let segs: Vec<&str> = interior.iter().map(String::as_str).collect();
        let Ok(target) = mod_walk(tree, &at, &segs) else {
            // the row's interior does not walk (the spelling's own use
            // line owns that refusal) — the walked module is the answer
            return ReexportEdge::Declaring(cur_mod);
        };
        at = target;
        chain.push(cur_mod);
        cur_mod = at;
        cur_name = leaf.clone();
    }
}

/// The binder kinds the one-name registry distinguishes — the
/// duplicate diagnostic's citation word (`the <word> already declares
/// it in this file`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NameKind {
    Struct,
    Enum,
    Interface,
    Alias,
    Fn,
    ModuleConst,
    Mod,
    Use,
}

impl NameKind {
    /// The citation word in the decl-shape duplicate message.
    pub fn word(self) -> &'static str {
        match self {
            NameKind::Struct => "struct",
            NameKind::Enum => "enum",
            NameKind::Interface => "interface",
            NameKind::Alias => "alias",
            NameKind::Fn => "fn",
            NameKind::ModuleConst => "module const",
            NameKind::Mod => "`mod` edge",
            NameKind::Use => "use",
        }
    }
}

pub struct Ctx<'a> {
    pub ast: &'a Ast,
    /// the module's interner: a clone of the AST's at construction (so all
    /// source ids resolve), extended here with synthesized names — type
    /// instantiations (`Array<i32>`), trait instantiations. Moves into the
    /// emitted `Program`.
    pub interner: Interner,
    /// every name the module's `use` statements wrote — the binding
    /// gate for used surfaces (the prelude is used,
    /// never ambient)
    pub used: std::collections::HashSet<IdentId>,
    pub diags: Vec<Diag>,
    /// Names whose binding `let` FAILED (sibling recovery): a later
    /// statement's use of one fails SILENTLY — the real cause is
    /// already on the diag list, and a second diagnostic ("unknown
    /// name") would read as a false error for a name the programmer
    /// plainly declared. Block-scoped: the block loops insert on a
    /// failed `let` and remove at exit, so shadowing and lifetimes
    /// stay exact.
    pub poisoned: std::collections::HashSet<IdentId>,
    pub types: TypeTable,
    pub ifaces: Vec<IfaceDesc>,
    pub iface_decls: Vec<(IdentId, IfaceDeclInfo)>,
    /// type aliases: `type X = A;` / `type X = A | B;`
    pub aliases: Vec<AliasDecl>,
    /// the sequence-contract trait id once referenced (`Iter`) —
    /// the sequence-lowering path keys on this, never on the trait's name

    /// the iterable-contract trait id once referenced (`Iterable`)
    /// — `for..of` lowers through the registered impl
    pub funcs: Vec<FuncCode>,
    pub consts: Vec<ConstVal>,
    pub exports: Vec<(IdentId, u32)>,
    // decl tables
    pub enums: Vec<(IdentId, EnumDecl)>,
    pub datas: Vec<(IdentId, DataDecl)>,
    /// the demand-recorded itable fills: every (concrete type ×
    /// interface) pair a boxing site proved (the declaration admitted
    /// the widen). build_vtables materializes one row per pair —
    /// each interface member slot binding the concrete type's own
    /// inherent member. Demand-driven (finiteness: keyed by the
    /// spelled sites), never a registration scan.
    pub iface_fills: Vec<(TypeId, u32)>,
    pub iface_fill_set: std::collections::HashSet<(TypeId, u32)>,
    /// used types' crossable declared impls (consumer-side iface ids)
    pub extern_type_impls: std::collections::HashMap<TypeId, Vec<u32>>,
    /// used generic templates' declared impl rows (iface-object TypeIds)
    pub extern_generic_impls: std::collections::HashMap<IdentId, Vec<TypeId>>,
    /// the generic impl templates' parameter names, in declaration order
    /// (the same rows as `extern_generic_impls`; used when a carried
    /// instantiation's base name was never bound in this file)
    pub extern_generic_impl_params: std::collections::HashMap<IdentId, Vec<IdentId>>,
    /// the generic type's TEMPLATE row, keyed by its base name — registered
    /// for every exported generic so a factory-carried instantiation can
    /// find the inherent surface without a source spelling of the name
    pub extern_generic_templates: std::collections::HashMap<IdentId, TypeId>,
    /// the emitted (type, interface) declaration pairs
    pub type_impls: Vec<(TypeId, u32)>,
    /// the per-type memo behind [`Ctx::declared_impls`]
    decl_impls_cache: std::collections::HashMap<TypeId, Option<Vec<u32>>>,
    /// the interface bounds in scope for THIS unit's generic items
    /// (`fn f<T requires Shape>` / struct requires naming an interface):
    /// generic param ident → interface id. The mirror-body law reads
    /// these — a member call on a carried instantiation binds through
    /// the bound's descriptor.
    pub iface_bounds: std::collections::HashMap<IdentId, u32>,
    /// the REQUESTER-CARRIED type rows (the seed blocks): dense range
    /// → the rows this unit carries as bare data (an owner-anchored
    /// mirror body sees the consumer's types, never its impls), plus
    /// each carried row's home spec (the mirror ledger's owner anchor).
    pub carried_dense: Vec<(u32, u32)>,
    pub carried_names: std::collections::HashMap<String, String>,
    /// the requester-carried declared-conformance rows: type name text →
    /// interface ids (mapped into THIS unit's table at the seed attach).
    /// A carried row with a visible proof may cross an interface
    /// boundary; a carried row with none is refused, never admitted into
    /// an empty fill.
    pub carried_impls: std::collections::HashMap<String, Vec<u32>>,
    /// the owner override for the next mirrored method inst (the
    /// carried-type law: the mirror's ledger row names the type's HOME
    /// unit, so link unifies it with the real body)
    pub pending_mirror_owner: Option<String>,
    pub module_consts: Vec<ModuleConstRow>,
    // name → index maps
    pub fn_index: Vec<IdentId>,
    /// free fn decl nodes: (name, Fn node)
    pub fn_nodes: Vec<(IdentId, Handle<FnNode>)>,
    /// lambda capture lists, filled when the lambda is created:
    /// the instantiation's fid → one `Capture` per capture. `cell:
    /// Some` marks a promoted binding — the closure shares the
    /// binding's slot cell (the capture law); `None` is the
    /// immediate-slot copy. Fid-keyed (not node-keyed): one lambda
    /// node compiles once per enclosing generic substitution, and
    /// each instantiation's closure carries its own captures-as-typed.
    pub lambda_info: std::collections::HashMap<u32, Vec<Capture>>,
    /// lambda signatures: the instantiation's fid → (resolved param
    /// types incl. expected-type inference, ret type, the creation
    /// site's substitution). The substitution re-arms the body
    /// compiler's type env — a lambda nested inside a generic
    /// fn/method resolves its annotations (and any lambda it creates)
    /// against the enclosing generics, which its own unit-local Inst
    /// key carries as the instantiation's identity.
    pub lambda_sigs: std::collections::HashMap<u32, LambdaSig>,
    /// `entry fn` names: the host-callable surface
    pub entries: Vec<IdentId>,
    /// the `entry fn` decl nodes (name, Fn node), index-aligned with
    /// [`Ctx::entries`] — the uniqueness gate cites the first entry's
    /// module from these (the name alone cannot: sibling same-name
    /// entries share one IdentId)
    pub entry_nodes: Vec<(IdentId, Handle<FnNode>)>,
    /// used functions, bound before body compilation:
    /// `(binding file mod path, name)` -> signature + the exporter's
    /// scope-qualified function id. Per-file (the per-file binding
    /// law): a `use` binds ITS OWN file — file A's `use pkga::{dup}`
    /// and file B's `use pkgb::{dup}` are two live bindings. Ambient
    /// primitive rows bind under [`AMBIENT_SITE`], the wildcard site
    /// every module resolves through; core's `pub` fns are use-gated.
    pub extern_fns: std::collections::HashMap<(String, IdentId), ExternFn>,
    /// The host future lane's minted machinery, one per async host fn
    /// this unit calls (phase 4): `(binding file, extern fn name)` ->
    /// layout (the hidden `#hframe@` frame type, the `__start` thunk,
    /// the Future inst). Idempotent per (file, fn) — the mint runs at
    /// the first call site of that file's binding.
    pub host_async: std::collections::HashMap<(String, IdentId), HostAsyncLayout>,
    /// core's primitive numeric methods: method
    /// name → `(receiver prim, lowering id)` — ambient on primitives
    pub builtin_impls: std::collections::HashMap<IdentId, Vec<(TypeId, rut_core::ops::Intrinsic)>>,
    /// used constants (native modules: `calc::PI`):
    /// `(binding file, name)` -> (type, bits) — per-file
    pub extern_consts: std::collections::HashMap<(String, IdentId), (TypeId, u64)>,
    /// used types: `(binding file, name)` -> the exporter's
    /// scope-qualified type id — per-file (the binding law)
    pub extern_types: std::collections::HashMap<(String, IdentId), TypeId>,
    /// used types spelled `struct Name(Wrapped);` — the call
    /// construction's arming set, keyed by `(binding file, the bound
    /// NAME)` (the construction site has the name, and the flag is the
    /// nominal struct's, not the row's) — per-file
    pub extern_newtypes: std::collections::HashSet<(String, IdentId)>,
    /// used core builtin ifaces: name -> contract
    /// (`Disposal`/`Index`/`Iterable`)
    /// ifaces exported by used modules' surfaces:
    /// name -> the descriptor registered in this module's table. The
    /// name binds only when the module used it — the use-both gate.
    pub extern_iface_decls: std::collections::HashMap<IdentId, ExternIface>,
    /// trait impls registered by used modules' surfaces
    /// used enums (the linkable-structs phase): `(binding file, name)`
    /// → (the enum's type id, its members as bound) — a used enum's
    /// member paths (`EncodeErrorKind.Depth`) resolve through this
    /// registry; the descriptor row itself rides the carried type
    /// block. Per-file (the binding law).
    pub extern_enums: std::collections::HashMap<(String, IdentId), ExternEnumRow>,
    /// inherent method surfaces bound from used modules' surfaces (the
    /// linkable-structs phase): the struct-method rows a consumer's
    /// `b.append(..)` / `Logger.new(..)` resolve through
    pub extern_inherents: Vec<ExternInherent>,
    /// the `[constructor]` designation registry (the third designated
    /// surface): struct name → the member the call form `Name(..)`
    /// lowers to. Filled at collect for this module's own structs and
    /// at surface binding for used/linked ones (the marker byte crosses
    /// the surface row); the 1-seg call's fallback reads it. A newtype
    /// never registers — its `Name(v)` surface already IS the
    /// construction, the marker diagnoses there.
    pub struct_ctors: std::collections::HashMap<IdentId, IdentId>,
    /// generic fns bound from used modules' surfaces:
    /// `(binding file, name)` → the placeholder signature + parameter
    /// names. The call mints the mirror instantiation and requests the
    /// body from the owner. Per-file (the binding law).
    pub extern_generic_fns: std::collections::HashMap<(String, IdentId), ExternGenericFn>,
    /// the emit-closure signature of each desugared `for..of`,
    /// recorded at the creation site and read when the queue compiles the fn:
    /// the instantiation's fid → (element type, captures, the loop var's
    /// cell when the loop var itself is captured — the emit closure
    /// binds it cell-backed and stores the incoming element into the
    /// shared cell at frame entry, so both loop forms see one variable —
    /// and the header's `mut` flag, the loop var's write law in the
    /// body). Fid-keyed: one loop body may compile under several
    /// enclosing generic substitutions, each with its own element typing.
    pub for_of_sigs: std::collections::HashMap<u32, ForOfSig>,
    /// core's compiler-lowered intrinsics bound in a file (the
    /// bodyless `pub fn` rows): `(binding file, name)` — the name is
    /// callable only where its `use` was written.
    pub core_intrinsics: std::collections::HashSet<(String, IdentId)>,
    /// Dep modules bound by a use (`use calc::{ math }`) — the
    /// module-qualified access forms (`math::sqrt(x)`, `math::PI`, and
    /// the pkg-rooted `calc::math::sqrt(x)`) resolve through these
    /// rows. Keyed `(binding file, module name)`; the pkg-name root
    /// binds under [`AMBIENT_SITE`] (a declared dep's tree is the
    /// whole unit's naming, like the trait lane). Per-file for the
    /// module spellings (the binding law).
    pub extern_mods: std::collections::HashMap<(String, IdentId), DepMod>,
    /// instantiated generic types: id -> (decl, type args)
    pub inst_data: std::collections::HashMap<TypeId, (IdentId, Vec<TypeId>)>,
    /// monomorphization cache: (decl, type args) -> id
    pub type_inst: std::collections::HashMap<(IdentId, Vec<TypeId>), TypeId>,
    /// generic-trait instantiation cache: (trait, type args) -> trait id
    pub iface_inst: std::collections::HashMap<(IdentId, Vec<TypeId>), u32>,
    /// the async handle's closed vocabulary: the core `Future<T>` struct
    /// instantiation → its element (the `h` box erases the frame, so the
    /// element has no structural home in the struct row).
    pub future_elems: std::collections::HashMap<u32, TypeId>,
    /// core's `Future<T>` generic template, recorded from the compiled
    /// core surface whether or not this file spelled the name — the
    /// weave mints struct instances without a source `use`.
    pub future_generic: Option<ExternGeneric>,
    /// the await shell: a canonical five-field frame view keyed by the
    /// answer element. `await` unwraps the struct's `h` box and types the
    /// result with this row (the engine frame's fixed prefix; the
    /// verifier's field indexing needs the static shape).
    pub future_frames: std::collections::HashMap<TypeId, TypeId>,
    /// the async weave's engine-minted types: the `RunContext`
    /// cx record (lazily interned once), and per-async-fn hidden frame
    /// types with their checkpoint enums. Engine frames are exactly the
    /// types `await` accepts in v1 — the probe reads the engine-reserved
    /// state field, so the operand must be an engine-woven future.
    pub run_context_ty: Option<TypeId>,
    pub engine_frames: std::collections::HashSet<TypeId>,
    /// engine-vtable fills the minted impls contribute: (target type,
    /// trait slot, func id) — the frame's `Future::yield` row and the
    /// sleep future's engine-backed row. `build_vtables` applies them
    /// after the ordinary impl walk (the minted impls have no AST
    /// method nodes for the ordinary path to walk).
    pub extra_vtable_fills: Vec<(TypeId, u32, u32)>,
    /// whether the engine-backed sleep future machinery is already minted
    pub sleep_minted: bool,
    /// the engine-backed select/completer futures: composite answer (or
    /// element answer) → the minted frame type — idempotent per answer
    pub select_minted: std::collections::HashMap<(TypeId, TypeId), TypeId>,
    pub completer_minted: std::collections::HashMap<TypeId, TypeId>,
    pub select_all_minted: std::collections::HashMap<TypeId, TypeId>,
    /// per compiled async fn: the minted frame type, checkpoint enum,
    /// Future instantiation and its yield's vtable slot — minted by the
    /// weave before the body compiles, read by every call site
    pub async_layout: std::collections::HashMap<u32, AsyncLayout>,
    /// the exported async fns' start wrappers (plan10 phase 3): woven
    /// fid → the `#start@` wrapper's fid. The wrapper IS the crossing
    /// ABI — declared params in, the armed frame cell out — and the
    /// surface row's `local` names it. Idempotent per woven fid.
    pub async_starts: std::collections::HashMap<u32, u32>,
    /// the crossed async calls' annotation layouts (plan10 phase 3):
    /// `(binding file, extern fn name)` → the frame/ckpt rows the
    /// importing register statically spells. ANNOTATION only — the
    /// runtime cell is the exporter's (minted by its start wrapper);
    /// the await's field ops verify against these rows' fixed prefix.
    /// Idempotent per (file, fn) — the host lane's mint law.
    pub crossed_async: std::collections::HashMap<(String, IdentId), AsyncLayout>,
    /// the `async { }` blocks' mint plans (v20): block node → captures
    /// (the frame's value fields, first-reference order) + the answer
    /// type + the infer-pass flag. Recorded by the block's call site
    /// BEFORE the weave queues; the weave reads it when the block
    /// instantiation compiles. Fid-keyed: one block node may compile
    /// under several enclosing generic substitutions (the reseeded
    /// multi-seed shape) and each instantiation's plan is its own.
    pub async_block_sigs: std::collections::HashMap<u32, AsyncBlockSig>,
    /// the infer passes' harvest: block fid → each `return`'s found
    /// type, in order. The call site unifies it into the answer type and
    /// re-weaves when the first guess missed.
    pub async_block_founds: std::collections::HashMap<u32, Vec<TypeId>>,
    /// frame type → (yield's vtable slot) — the await expansion reads
    /// this to aim its `CallI` at the awaited frame's woven yield
    pub frame_yield_slot: std::collections::HashMap<TypeId, u32>,
    /// whether `use` is resolved by the driver (module loading on)
    pub allow_uses: bool,
    /// this unit's own pkg spec (= the module name). Every decl's
    /// origin IS its module — source crosses no boundary since the
    /// linkable-structs phase retired splicing, so the orphan rule's
    /// inputs are this spec and the bound names' exporters
    /// ([`Ctx::extern_origins`]).
    pub own_spec: String,
    /// The module inputs (phase 3): the file layout + scope tree this
    /// compilation resolves against. Flat by default — a single-file
    /// package resolves exactly as before.
    pub mods: ModInputs,
    /// The module currently being resolved/compiled: set per collected
    /// item (its declaring file), per compiled fn/method body (its
    /// decl's file), and around every on-behalf-of-a-decl resolution
    /// (fields, signatures, surfaces). `""` = the pkg root.
    pub cur_mod: String,
    /// Every `use`-bound name → the mod paths whose files bound it
    /// (uses are per file: the binding gate for used surfaces from
    /// other packages). Empty = flat (the unit's own uses gate
    /// everything, exactly as before).
    pub use_sites: std::collections::HashMap<IdentId, Vec<String>>,
    /// The FIRST spelling of every file-scope name — the one-name
    /// registry (the per-file one-name law): `(mod path, name)` →
    /// (the binding kind, the item's span, the use head when the
    /// binder is a `use` leaf). Keyed per FILE (module ↔ file is 1:1),
    /// so sibling modules never meet. Every collect pass writes it in
    /// order (uses → types/`mod` edges → fns/consts); the SECOND
    /// registration errors, citing the first.
    pub one_name: std::collections::HashMap<(String, IdentId), (NameKind, Span, Option<String>)>,
    /// The packages this unit's `use` statements name — a qualified
    /// head that names one of these is the cross-package spelling the
    /// position grammar refuses, and the diagnostic names the use fix.
    pub used_pkgs: std::collections::HashSet<String>,
    /// The own-package `use` bindings (the intra-package import):
    /// `(binding mod path, name)` → the target module, recorded by the
    /// graph compiler's validated own lane. A bare name bound by
    /// `use imp::{ X }` resolves through the TARGET module's decls in
    /// the file whose `use` wrote it — the dep surfaces' per-file law,
    /// pointed inside the package.
    pub own_uses: std::collections::HashMap<(String, IdentId), String>,
    /// the origin pkg of every bound (used) name: a used
    /// type's or trait's DECLARING pkg, recorded beside the binding —
    /// the origin map covers only spliced text, a linked dep contributes
    /// no text, so its names carry their exporter's spec here
    pub extern_origins: std::collections::HashMap<IdentId, String>,
    /// core's import-gated `pub` names, keyed by IdentId — a
    /// resolution miss that hits it names the fix: `use core::{ Name }`.
    /// Filled from the compiled core surface's exported rows.
    pub pub_core: std::collections::HashSet<IdentId>,
    /// every value-lane name the mounted dep surfaces EXPORT (fns,
    /// generic fns, consts, types) — the terminal-miss hint's input:
    /// a name in here that no `use` bound in this file spells the
    /// exact fix ("no `use` statement names it") instead of a plain
    /// unknown-name.
    pub dep_exports: std::collections::HashSet<IdentId>,
    // instantiation queue
    pub inst_map: std::collections::HashMap<Inst, u32>,
    queue: Vec<Inst>,
    /// The one-resolution law's memo: a signature annotation resolves
    /// once per fn (per context — node × substitution × `Self` ×
    /// module) and every consumer reads the remembered answer — the
    /// dead-roots trait-object question, the body compile, and a call
    /// site's expected-type read. A failed resolution therefore
    /// diagnoses once, at its declaration, however many lanes consult
    /// the signature.
    sig_memo: std::collections::HashMap<SigKey, TypeId>,
    /// the pkg whose source declared each record/enum: spliced decls
    /// carry their splice origin, linked generics their exporter, own
    /// decls this unit — the instantiation ledger's owner anchor
    /// (`(owner, decl, args)` keys are global across the graph)
    pub decl_owner: std::collections::HashMap<IdentId, String>,
    /// generic templates bound from used modules' surfaces (see
    /// [`ExternGeneric`])
    pub extern_generics: std::collections::HashMap<IdentId, ExternGeneric>,
    /// requests this unit routed to declaring packages (see
    /// [`InstRequest`]) — deduplicated, emission order
    pub inst_requests: Vec<InstRequest>,
    requests_seen: std::collections::HashSet<(String, String, Vec<TypeId>, String)>,
    /// instantiations the graph seeded into this unit (the owner side of
    /// a request): `(decl, args)` — materialized after collect, before
    /// the compile roots
    pub seeded_insts: Vec<(String, Vec<TypeId>, Vec<String>)>,
    /// the graph-seeded GENERIC FN bodies: `(fn name, type arguments)`
    /// — the owner side of a consumer's mirrored fn call
    pub seeded_fns: Vec<(String, Vec<TypeId>)>,
    /// the requesters' own impl registrations (trait text, target in
    /// the requester's scope, method rows scope-qualified likewise) —
    /// registered after `collect`, when the trait table exists
    pub seed_impls: Vec<SeedImplRow>,
    /// the mirrored GENERIC-TARGET impl methods: `(trait text, target
    /// row in the requester's space, method text)` — the owner mints
    /// the template impl at the concrete target and compiles the body
    pub seeded_impl_methods: Vec<(String, TypeId, String)>,
    /// the instantiation ledger rows this unit minted (type + fn) —
    /// copied onto the Program for link's unification
    pub ledger_types: Vec<rut_core::binary::InstTy>,
    pub ledger_fns: Vec<rut_core::binary::InstFn>,
    /// The template window (v22): the (parameter, `#<param>` placeholder
    /// row) pairs of the generic decl whose TEMPLATE the pass is
    /// compiling. Inside the window, a bound-member call the placeholder
    /// row cannot resolve (`T::decode(r)` / `v.encode(w)`) mints a
    /// bodyless STUB instead — the wire's `TemplateRow` records it and
    /// the link-side materialization resolves each against the concrete
    /// argument's own surface. Empty outside the pass.
    pub template_params: Vec<(IdentId, TypeId)>,
    /// The bound-member stubs minted during the template window:
    /// `(stub fid, parameter placeholder row, member name)`.
    pub member_stubs: Vec<(u32, TypeId, IdentId)>,
    /// The template window's first fid (v22): every func at or above it
    /// compiles as a TEMPLATE (its substitution is the placeholder
    /// rows). `u32::MAX` outside the pass — no body is a template.
    pub template_first_fid: u32,
    /// The instantiation span currently resolving a generic record's
    /// template fields (the map key-admission deferral): while set, a
    /// concrete `map<bad-key, V>` is MINTED without diagnosing so
    /// `check_map_field_keys` reports once at the instantiation that
    /// created it, never at the field's declaration spelling.
    pub map_key_instantiation: Option<Span>,
}

/// A used function: the exporter's scope-qualified id and signature.
/// `is_async`/`host` are the host future lane's fields (a decl/native
/// exporter's `host async fn`): the call site weaves into the minted
/// frame whose rows register under `host`.
#[derive(Clone, Debug)]
pub struct ExternFn {
    pub func: u32,
    pub params: Vec<TypeId>,
    pub ret: TypeId,
    pub is_async: bool,
    pub host: Option<String>,
}

/// A dep module bound by a use — the module's exported member rows,
/// composed off the dep's surface (whose module rows spell their path
/// qualified: `math::sqrt`, the host rows' `net::connect` convention).
/// The qualified forms resolve through it: `math::sqrt(x)` and
/// `math::PI` after `use calc::{ math }`, and the pkg-rooted
/// `calc::math::sqrt(x)` through the [`crate::check::AMBIENT_SITE`]
/// binding of the dep's name.
#[derive(Clone, Debug, Default)]
pub struct DepMod {
    /// the module's exported concrete fns: member name → row
    pub fns: std::collections::HashMap<IdentId, ExternFn>,
    /// the module's exported GENERIC fns (the mirror-instantiation
    /// lane): member name → placeholder signature + owner
    pub generic_fns: std::collections::HashMap<IdentId, ExternGenericFn>,
    /// the module's exported constants (manifest consts, a `pub use`
    /// re-export): member name → (type, raw bits)
    pub consts: std::collections::HashMap<IdentId, (TypeId, u64)>,
    /// the `pub mod` children, for deeper walks (`calc::math::deep::f()`)
    pub children: std::collections::HashMap<IdentId, DepMod>,
}

/// The minted machinery of one async host fn (the host future lane,
/// phase 4): the hidden `#hframe@` frame type the call site
/// instantiates, the `__start` thunk's fid the call dispatches to, and
/// the `Future<ret>` instantiation the result widens through.
#[derive(Clone, Copy)]
pub struct HostAsyncLayout {
    pub frame_ty: TypeId,
    pub start_fid: u32,
    pub fut_inst: u32,
}

/// A trait exported by a used module's surface: the id of
/// the descriptor registered in THIS module's trait table, and the
/// trait's generic parameter count. The NAME resolves only when the
/// module used it — the gate is the use-both rule's enforcement point,
/// so an impl whose trait was never `use`d stays
/// invisible to dispatch but visible to the "use `I` .." diagnostic.
#[derive(Clone, Debug)]
pub struct ExternIface {
    pub id: u32,
    pub generics: usize,
}

/// One used struct's inherent method surface (the linkable-structs
/// phase): the exporter's struct row and its method signatures + fn
/// ids. `target` is packed with the exporter's scope — a plain
/// struct's own row, a generic struct's TEMPLATE row (signatures spell
/// the `#<param>` placeholder rows a call site substitutes per
/// instantiation; `local` is zero — the bodies ride the owner-side
/// request machinery, keyed by the struct name via
/// [`Ctx::extern_generics`]).
#[derive(Clone, Debug)]
pub struct ExternInherent {
    pub target: TypeId,
    /// (name, argument types with the receiver excluded, return, fn
    /// local, instance-vs-struct, the method's own generic parameters)
    pub methods: Vec<rut_core::binary::SurfaceMethod>,
}

/// A used module's exported GENERIC fn: the owner pkg, the parameter
/// names in order, and the `#<param>`-spelled signature the call site
/// typechecks (and infers) against.
#[derive(Clone, Debug)]
pub struct ExternGenericFn {
    pub owner: String,
    pub params: Vec<IdentId>,
    pub args: Vec<TypeId>,
    pub ret: TypeId,
}

/// One `requires` member: a concrete type (exact `TypeId`
/// equality) or an interface (its declared conformance).
#[derive(Clone, Copy, Debug)]
pub(crate) enum BoundMember {
    Concrete(TypeId),
    Trait(u32),
}

/// Display text of a bound/target type node — `A`, `A | B`, `Array<T>`
/// (diagnostics name the bound).
pub(crate) fn bound_ty_str(ctx: &Ctx, node: TyRef) -> String {
    match node {
        TyRef::Path(h) => {
            let segs = &h.get(ctx.ast).segs;
            let mut s = segs
                .iter()
                .map(|sg| ctx.name(sg.name.ident).to_string())
                .collect::<Vec<_>>()
                .join("::");
            let last = segs.last().expect("path has a segment");
            if !last.generics.is_empty() {
                s.push_str(&format!(
                    "<{}>",
                    last.generics
                        .iter()
                        .map(|&g| bound_ty_str(ctx, g))
                        .collect::<Vec<_>>()
                        .join(", ")
                ));
            }
            s
        }
        TyRef::Union(h) => h
            .get(ctx.ast)
            .elems
            .iter()
            .map(|&e| bound_ty_str(ctx, e))
            .collect::<Vec<_>>()
            .join(" | "),
        _ => String::new(),
    }
}

/// The compiler-pass result: `Err(())` means a diag has already been
/// recorded in the shared table — the diags ARE the report; the unit
/// is the contract, never a missing error type. `TyKind::Err` rides
/// beside them as the in-table poison: minted by every failing type
/// resolution (the failure's own diag emitted at the mint), quiet in
/// every later lane — no diagnostic is ever minted FROM it — and
/// never checked as a real type (`widens` accepts it unconditionally,
/// the verdict lanes skip it).
pub type TcResult<T> = Result<T, ()>;

impl<'a> Ctx<'a> {
    pub fn new(ast: &'a Ast) -> Ctx<'a> {
        Ctx::new_scoped(ast, 1)
    }

    /// A module compiled under its own scope.
    pub fn new_scoped(ast: &'a Ast, scope: rut_core::ScopeId) -> Ctx<'a> {
        // the interner clones the AST's — every source id resolves
        // identically; synthesized names intern here only.
        let interner = ast.interner().clone();
        Ctx {
            ast,
            interner,
            used: std::collections::HashSet::new(),
            diags: Vec::new(),
            poisoned: std::collections::HashSet::new(),
            types: TypeTable::boot_scoped(scope),
            ifaces: Vec::new(),
            iface_decls: Vec::new(),
            aliases: Vec::new(),
            funcs: Vec::new(),
            consts: Vec::new(),
            exports: Vec::new(),
            enums: Vec::new(),
            datas: Vec::new(),
            module_consts: Vec::new(),
            fn_index: Vec::new(),
            fn_nodes: Vec::new(),
            lambda_info: std::collections::HashMap::new(),
            lambda_sigs: std::collections::HashMap::new(),
            entries: Vec::new(),
            entry_nodes: Vec::new(),
            extern_fns: std::collections::HashMap::new(),
            host_async: std::collections::HashMap::new(),
            builtin_impls: std::collections::HashMap::new(),
            extern_consts: std::collections::HashMap::new(),
            extern_types: std::collections::HashMap::new(),
            extern_newtypes: std::collections::HashSet::new(),
            extern_iface_decls: std::collections::HashMap::new(),
            iface_fills: Vec::new(),
            iface_fill_set: std::collections::HashSet::new(),
            extern_type_impls: std::collections::HashMap::new(),
            extern_generic_impls: std::collections::HashMap::new(),
            extern_generic_impl_params: std::collections::HashMap::new(),
            extern_generic_templates: std::collections::HashMap::new(),
            type_impls: Vec::new(),
            decl_impls_cache: std::collections::HashMap::new(),
            iface_bounds: std::collections::HashMap::new(),
            carried_dense: Vec::new(),
            carried_names: std::collections::HashMap::new(),
            carried_impls: std::collections::HashMap::new(),
            pending_mirror_owner: None,
            extern_inherents: Vec::new(),
            struct_ctors: std::collections::HashMap::new(),
            extern_enums: std::collections::HashMap::new(),
            extern_generic_fns: std::collections::HashMap::new(),
            for_of_sigs: std::collections::HashMap::new(),
            core_intrinsics: std::collections::HashSet::new(),
            extern_mods: std::collections::HashMap::new(),
            inst_data: std::collections::HashMap::new(),
            type_inst: std::collections::HashMap::new(),
            iface_inst: std::collections::HashMap::new(),
            future_elems: std::collections::HashMap::new(),
            future_generic: None,
            future_frames: std::collections::HashMap::new(),
            run_context_ty: None,
            engine_frames: std::collections::HashSet::new(),
            extra_vtable_fills: Vec::new(),
            sleep_minted: false,
            select_minted: std::collections::HashMap::new(),
            completer_minted: std::collections::HashMap::new(),
            select_all_minted: std::collections::HashMap::new(),
            async_layout: std::collections::HashMap::new(),
            async_starts: std::collections::HashMap::new(),
            crossed_async: std::collections::HashMap::new(),
            async_block_sigs: std::collections::HashMap::new(),
            async_block_founds: std::collections::HashMap::new(),
            frame_yield_slot: std::collections::HashMap::new(),
            allow_uses: false,
            own_spec: String::new(),
            mods: ModInputs::flat(),
            cur_mod: String::new(),
            use_sites: std::collections::HashMap::new(),
            one_name: std::collections::HashMap::new(),
            used_pkgs: std::collections::HashSet::new(),
            own_uses: std::collections::HashMap::new(),
            extern_origins: std::collections::HashMap::new(),
            pub_core: std::collections::HashSet::new(),
            dep_exports: std::collections::HashSet::new(),
            inst_map: std::collections::HashMap::new(),
            queue: Vec::new(),
            sig_memo: std::collections::HashMap::new(),
            decl_owner: std::collections::HashMap::new(),
            extern_generics: std::collections::HashMap::new(),
            inst_requests: Vec::new(),
            requests_seen: std::collections::HashSet::new(),
            seeded_insts: Vec::new(),
            seeded_fns: Vec::new(),
            seeded_impl_methods: Vec::new(),
            seed_impls: Vec::new(),
            ledger_types: Vec::new(),
            ledger_fns: Vec::new(),
            template_params: Vec::new(),
            member_stubs: Vec::new(),
            template_first_fid: u32::MAX,
            map_key_instantiation: None,
        }
    }

    /// The `core` not-in-scope diagnostic: an import-gated core `pub`
    /// name names the fix exactly —
    /// `` `Disposal` is not in scope — `use core::{ Disposal }` ``.
    /// `None` when `n` is not one — the caller keeps its ordinary
    /// message (retired names are ordinary identifiers: they fall to
    /// the caller's plain unknown-name diagnostic). Every core name
    /// that can MISS is gated under the ambient-vocabulary law — the
    /// one ambient core name (`opaque`) resolves as a type head, so no
    /// ambient lane reaches this door.
    pub fn not_in_core_scope(&self, n: IdentId) -> Option<String> {
        self.pub_core.contains(&n).then(|| {
            let name = self.name(n).to_string();
            format!("`{name}` is not in scope — `use core::{{ {name} }}`")
        })
    }

    // ---- file-module resolution helpers (phase 3) ----

    /// The file module a declaration belongs to: its span's byte start
    /// falls in exactly one mounted file's range (flat inputs answer
    /// `""`).
    pub fn mod_of(&self, sp: Span) -> &str {
        self.mods.file_of(sp.lo)
    }

    /// The visibility predicate (the flat `is_pub = vis == Vis::Pub`
    /// grown up): may `from` see a decl declared in `def_mod` with
    /// visibility `vis`? Paths are pkg-relative, `""` is the root —
    /// the free-standing [`vis_crosses`] is the one law.
    pub(crate) fn vis_crosses(&self, from: &str, def_mod: &str, vis: Vis) -> bool {
        vis_crosses(from, def_mod, vis)
    }

    /// The qualified-head walk: `name` must be a `mod` child of the
    /// current module or of one of its ancestors, nearest scope wins.
    /// Answers the child's mod path. One extra law: the unit's OWN pkg
    /// name names the root module (the only spelling that reaches the
    /// root's decls from a child — `pkg::helper` from `pkg/grid`).
    /// The shared law [`mod_head`] is the one home; this reads the
    /// ctx's tree and spec into it.
    pub(crate) fn resolve_mod_head(&self, from: &str, name: IdentId) -> Option<String> {
        mod_head(&self.mods, &self.own_spec, from, self.name(name))
    }

    /// Walk a qualified path's INTERIOR segments as child mods: each
    /// must be a `mod` child of the module the previous segment
    /// resolved to. Answers the final module; `Err` names the first
    /// segment that is not a module there, with the path walked so far
    /// (the error's "under" spelling). The shared law [`mod_walk`] is
    /// the one home; this reads the ctx's tree into it and maps the
    /// failing index back to its identifier.
    pub(crate) fn walk_mod_path(
        &self,
        start: &str,
        segs: &[PathSeg],
    ) -> Result<String, (IdentId, String)> {
        let segs_txt: Vec<&str> = segs.iter().map(|s| self.name(s.name.ident)).collect();
        mod_walk(&self.mods, start, &segs_txt).map_err(|(i, cur)| (segs[i].name.ident, cur))
    }

    /// Is the name use-bound by the CURRENT file? The STRICT per-file
    /// gate — the `None => true` ambient arm is gone (the per-file
    /// binding law): a name no `use` wrote is bound nowhere. Serves
    /// the lanes whose tables stay unit-global by law (iface
    /// descriptors, generic templates — impls may live in a different
    /// module than their trait); every re-keyed value-lane table
    /// answers per-file through its `(site, name)` key instead. An
    /// own-package binding claims the name for its file: the dep
    /// lanes must not bind it there.
    pub(crate) fn use_bound_in_file(&self, name: IdentId) -> bool {
        if self.own_uses.contains_key(&(self.cur_mod.clone(), name)) {
            return false;
        }
        self.use_sites
            .get(&name)
            .is_some_and(|sites| sites.contains(&self.cur_mod))
    }

    /// The module an own-package `use` binding in the CURRENT file
    /// targets — `use imp::{ X }` in the root targets `imp`. Owned:
    /// the ladder arms hold it across mutations. `None` = the name is
    /// not own-bound here (the dep lanes carry on).
    pub(crate) fn own_use_target(&self, name: IdentId) -> Option<String> {
        self.own_uses.get(&(self.cur_mod.clone(), name)).cloned()
    }

    /// A free fn declared in the CURRENT module (single-seg call /
    /// fn-value resolution). The flat path is unchanged: no layout,
    /// every fn answers.
    pub(crate) fn fn_is_here(&self, name: IdentId) -> bool {
        match self.fn_nodes.iter().find(|(n, _)| *n == name) {
            Some((_, node)) => self.mod_of(node.span(self.ast)) == self.cur_mod,
            None => false,
        }
    }

    /// An enum declared in module `m` (the mod-gated lookup family the
    /// resolution ladders read — `m` is the module a qualified path
    /// resolved to, or the current module for single-seg names).
    pub(crate) fn enum_in(&self, m: &str, name: IdentId) -> Option<EnumDecl> {
        let find = |m: &str| {
            self.enums
                .iter()
                .find(|(n, d)| *n == name && self.mod_of(d.node.span(self.ast)) == m)
                .map(|(_, d)| d.clone())
        };
        find(m).or_else(|| find(&self.reexport_declaring(m, name)?))
    }

    /// The current module's enum (single-seg resolution).
    pub(crate) fn enum_here(&self, name: IdentId) -> Option<EnumDecl> {
        self.enum_in(&self.cur_mod.clone(), name)
    }

    /// The current module's struct (single-seg resolution).
    pub(crate) fn data_here(&self, name: IdentId) -> Option<DataDecl> {
        self.data_in(&self.cur_mod.clone(), name)
    }

    /// The current module's interface (single-seg resolution).
    pub(crate) fn iface_here(&self, name: IdentId) -> Option<IfaceDeclInfo> {
        self.iface_in(&self.cur_mod.clone(), name)
    }

    /// The current module's type alias (single-seg resolution).
    pub(crate) fn alias_here(&self, name: IdentId) -> Option<AliasDecl> {
        self.alias_in(&self.cur_mod.clone(), name)
    }

    /// The "declared elsewhere" hint for a bare name that missed the
    /// current module: name the module, and point at the `use` fix
    /// first (the law's spelling for a legal sibling name) with the
    /// qualified spelling as the alternative.
    pub(crate) fn elsewhere_hint(&self, name: IdentId) -> Option<String> {
        let home = self.decl_home(name)?;
        if home == self.cur_mod {
            return None;
        }
        let n = self.name(name);
        if home.is_empty() {
            // the ROOT module: the use head is the package's own name
            // (the only spelling that reaches the root — a scoped
            // package is the only place this hint can fire)
            let head = if self.own_spec.is_empty() {
                String::new()
            } else {
                format!("`use {}::{{ {n} }}`", self.own_spec)
            };
            return Some(format!(
                "`{n}` is declared in the root module ({}) — bind it with {head}",
                self.mods.display(&home),
            ));
        }
        let q = home.replace('/', "::");
        Some(format!(
            "`{n}` is declared in module `{home}` ({}) — bind it with `use {q}::{{ {n} }}` (or qualify: `{q}::{n}`)",
            self.mods.display(&home),
        ))
    }

    /// The "bound elsewhere" hint: the name rides another file's
    /// `use` — write the `use` in this file. An own-package binding
    /// says where the name comes from (imported there from module X).
    pub(crate) fn use_elsewhere_hint(&self, name: IdentId) -> Option<String> {
        let sites = self.use_sites.get(&name)?;
        let other = sites.iter().find(|m| **m != self.cur_mod)?;
        let where_ = if other.is_empty() {
            "the root module".to_string()
        } else {
            format!("module `{other}`")
        };
        let note = match self.own_uses.get(&(other.clone(), name)) {
            Some(target) => format!(" (imported there from module `{target}`)"),
            None => String::new(),
        };
        Some(format!(
            "`{}` is bound by a `use` in {}{} — write the `use` in this file",
            self.name(name),
            where_,
            note
        ))
    }

    /// The "not bound" hint: the name IS a mounted dep's export, but
    /// no `use` statement of this compilation names it — the exact
    /// fix is writing one. `None` when the name is nobody's export
    /// (the caller keeps its plain unknown-name diagnostic).
    pub(crate) fn unbound_hint(&self, name: IdentId) -> Option<String> {
        self.dep_exports.contains(&name).then(|| {
            format!(
                "`{}` is not bound — no `use` statement names it",
                self.name(name)
            )
        })
    }

    /// A `pub use` row's full path in module `m` — the AST is the
    /// compiler's row source (the driver's `DeclRow` table is the
    /// graph's copy of the same rows). `None` = `m` has no re-export
    /// row for `name`.
    fn reexport_row(&self, m: &str, name: &str) -> Option<Vec<String>> {
        for it in self.ast.root().items(self.ast) {
            let ItemRef::Use(h) = it else { continue };
            let d = h.get(self.ast);
            if d.vis() == Vis::Self_ || self.mod_of(it.span(self.ast)) != m {
                continue;
            }
            if !d.names.iter().any(|n| self.name(n.ident) == name) {
                continue;
            }
            let mut path: Vec<String> = d
                .path
                .iter()
                .map(|n| self.name(n.ident).to_string())
                .collect();
            path.push(name.to_string());
            return Some(path);
        }
        None
    }

    /// The DECLARING module when `m` re-exports `name` — law 5's one
    /// walk, the rows read off the AST. `None` = `m` has no row for the
    /// name (it is the module's own business) or the edge cycles /
    /// leaves the package.
    fn reexport_declaring(&self, m: &str, name: IdentId) -> Option<String> {
        let n = self.name(name);
        self.reexport_row(m, n)?;
        match reexport_edge(
            &self.mods,
            &self.own_spec,
            |m, n| self.reexport_row(m, n),
            m,
            n,
        ) {
            ReexportEdge::Declaring(d) if d != m => Some(d),
            _ => None,
        }
    }

    /// A struct declared in module `m`.
    pub(crate) fn data_in(&self, m: &str, name: IdentId) -> Option<DataDecl> {
        let find = |m: &str| {
            self.datas
                .iter()
                .find(|(n, d)| *n == name && self.mod_of(d.node.span(self.ast)) == m)
                .map(|(_, d)| d.clone())
        };
        find(m).or_else(|| find(&self.reexport_declaring(m, name)?))
    }

    /// An interface declared in module `m`.
    pub(crate) fn iface_in(&self, m: &str, name: IdentId) -> Option<IfaceDeclInfo> {
        let find = |m: &str| {
            self.iface_decls
                .iter()
                .find(|(n, d)| *n == name && self.mod_of(d.node.span(self.ast)) == m)
                .map(|(_, d)| d.clone())
        };
        find(m).or_else(|| find(&self.reexport_declaring(m, name)?))
    }

    /// A type alias declared in module `m`.
    pub(crate) fn alias_in(&self, m: &str, name: IdentId) -> Option<AliasDecl> {
        let find = |m: &str| {
            self.aliases
                .iter()
                .find(|a| a.name == name && self.mod_of(a.node.span(self.ast)) == m)
                .cloned()
        };
        find(m).or_else(|| find(&self.reexport_declaring(m, name)?))
    }

    /// A free fn declared in module `m`.
    pub(crate) fn fn_in(&self, m: &str, name: IdentId) -> Option<Handle<FnNode>> {
        let find = |m: &str| {
            self.fn_nodes
                .iter()
                .find(|(n, node)| *n == name && self.mod_of(node.span(self.ast)) == m)
                .map(|(_, node)| *node)
        };
        find(m).or_else(|| find(&self.reexport_declaring(m, name)?))
    }

    /// A module `let` declared in module `m`.
    pub(crate) fn const_in(&self, m: &str, name: IdentId) -> Option<ModuleConstRow> {
        let find = |m: &str| {
            self.module_consts
                .iter()
                .find(|(n, _, init, _)| *n == name && self.mod_of(init.span(self.ast)) == m)
                .cloned()
        };
        find(m).or_else(|| find(&self.reexport_declaring(m, name)?))
    }

    /// Where does `name` live, if anywhere? The "declared elsewhere"
    /// hint's lookup: the first module whose tables declare it. `None`
    /// when the name is genuinely unknown (the caller keeps its plain
    /// unknown-name diagnostic).
    pub(crate) fn decl_home(&self, name: IdentId) -> Option<String> {
        if let Some((_, d)) = self.datas.iter().find(|(n, _)| *n == name) {
            return Some(self.mod_of(d.node.span(self.ast)).to_string());
        }
        if let Some((_, d)) = self.enums.iter().find(|(n, _)| *n == name) {
            return Some(self.mod_of(d.node.span(self.ast)).to_string());
        }
        if let Some((_, d)) = self.iface_decls.iter().find(|(n, _)| *n == name) {
            return Some(self.mod_of(d.node.span(self.ast)).to_string());
        }
        if let Some(a) = self.aliases.iter().find(|a| a.name == name) {
            return Some(self.mod_of(a.node.span(self.ast)).to_string());
        }
        if let Some((_, node)) = self.fn_nodes.iter().find(|(n, _)| *n == name) {
            return Some(self.mod_of(node.span(self.ast)).to_string());
        }
        if let Some((_, _, init, _)) = self.module_consts.iter().find(|(n, ..)| *n == name) {
            return Some(self.mod_of(init.span(self.ast)).to_string());
        }
        None
    }
    /// The type-table home (enum/data/iface/alias only) — the
    /// conservative cross-module duplicate message's lookup, and the
    /// qualified-leaf miss hint's "it lives in module X" clause.
    pub(crate) fn type_home(&self, name: IdentId) -> Option<String> {
        if let Some((_, d)) = self.datas.iter().find(|(n, _)| *n == name) {
            return Some(self.mod_of(d.node.span(self.ast)).to_string());
        }
        if let Some((_, d)) = self.enums.iter().find(|(n, _)| *n == name) {
            return Some(self.mod_of(d.node.span(self.ast)).to_string());
        }
        if let Some((_, d)) = self.iface_decls.iter().find(|(n, _)| *n == name) {
            return Some(self.mod_of(d.node.span(self.ast)).to_string());
        }
        if let Some(a) = self.aliases.iter().find(|a| a.name == name) {
            return Some(self.mod_of(a.node.span(self.ast)).to_string());
        }
        None
    }

    /// Is `name` declared as a TYPE (enum/data/iface/alias) in a module
    /// OTHER than the current one? The conservative cross-module
    /// duplicate gate's lookup: the type tables are NAME-keyed
    /// unit-wide (the `TypeTable` rows intern/dedup on the name, the
    /// instantiation ledger keys `InstTy` by it), so two same-named
    /// type decls would share one row and one layout. The one-name law
    /// scopes to the file for everything else; THIS pair keeps the
    /// retired program-wide refusal until the type rows carry their
    /// module.
    pub(crate) fn type_declared_elsewhere(&self, name: IdentId) -> bool {
        let here = self.cur_mod.clone();
        self.enums
            .iter()
            .any(|(n, d)| *n == name && self.mod_of(d.node.span(self.ast)) != here)
            || self
                .datas
                .iter()
                .any(|(n, d)| *n == name && self.mod_of(d.node.span(self.ast)) != here)
            || self
                .iface_decls
                .iter()
                .any(|(n, d)| *n == name && self.mod_of(d.node.span(self.ast)) != here)
            || self
                .aliases
                .iter()
                .any(|a| a.name == name && self.mod_of(a.node.span(self.ast)) != here)
    }

    /// The conservative cross-module type-duplicate message (the
    /// retired program-wide law's surviving half — see
    /// [`Ctx::type_declared_elsewhere`]); the caller fires it only for
    /// a decl in another module, so the home is always present.
    pub(crate) fn dup_type_msg(&self, name: IdentId) -> String {
        match self.type_home(name) {
            Some(home) => format!(
                "duplicate type name `{}` — already declared in module `{}` ({})",
                self.name(name),
                home,
                self.mods.display(&home)
            ),
            None => format!("duplicate type name `{}`", self.name(name)),
        }
    }

    /// The visibility-fix hint for a decl in `def_mod` with `vis`,
    /// seen from `from`. The loud half of the crossing gate: each tier
    /// names what would widen it.
    pub(crate) fn vis_hint(&self, name: IdentId, from: &str, def_mod: &str, vis: Vis) -> String {
        let n = self.name(name);
        match vis {
            Vis::Super => format!(
                "`{n}` is `pub(super)` — visible only in `{}`'s subtree, and `{from}` is outside it",
                parent_of(def_mod)
            ),
            _ => format!(
                "`{n}` is private to module `{def_mod}` — visible only inside it and its submodules; \
                 declare it `pub` (or `pub(pkg)`) to widen"
            ),
        }
    }

    /// The member-visibility law (struct members and body methods take
    /// the `pub` dial — `pub fn` exports cross-module, a plain
    /// `fn`/unannotated member is module-private): may the CURRENT
    /// module see `owner`'s member, whose declaration stands at
    /// `decl_node` with `mvis` (`None` = the module-private default)?
    /// `None` = visible; `Some` spells the crossing fix — the
    /// free-fn wording family, the owner prefixed. Struct FIELDS use the
    /// field lane below; body METHODS take the dial, so this helper is
    /// called for method nodes.
    pub(crate) fn member_vis_err(
        &self,
        owner: IdentId,
        decl_sp: Span,
        name: IdentId,
        mvis: Option<Vis>,
    ) -> Option<String> {
        let def_mod = self.mod_of(decl_sp);
        let vis = mvis.unwrap_or(Vis::Self_);
        let from = self.cur_mod.clone();
        if self.vis_crosses(&from, def_mod, vis) {
            return None;
        }
        Some(format!(
            "`{}.{}` — {}",
            self.name(owner),
            self.name(name),
            self.vis_hint(name, &from, def_mod, vis)
        ))
    }

    /// The member-visibility law, the FIELD lanes (a `.field` read, a
    /// field write, a literal naming the field): may the CURRENT module
    /// see `ty`'s field `name`? Two halves, one door:
    ///
    /// - a record this unit holds a DECL for (own structs, their
    ///   instantiations) answers from the AST — the decl's own member
    ///   list is the dial (the generic template keeps no resolved field
    ///   table; its instantiations re-read the decl). The field law has
    ///   the field's own dial, so a private field is visible only inside
    ///   its declaring module.
    /// - a record with no decl here (a used foreign struct, a mirror
    ///   instantiation — `find_data` misses) answers from the CARRIED
    ///   rows: the surface carries each field's dial ([`FieldVis`],
    ///   stamped at the exporter's collection, copied by every mirror
    ///   rebuild, riding the wire). `Pub` passes and every other dial
    ///   refuses cross-package (the strict check, never the module
    ///   predicate: `pub(pkg)` names one package, and this is not it).
    ///
    /// `None` = visible; `Some` spells the crossing fix — the phase-1
    /// wording family, the owner (the struct) prefixed.
    pub(crate) fn field_vis_err(&self, ty: TypeId, name: IdentId) -> Option<String> {
        let dname = self
            .inst_data
            .get(&ty)
            .map(|(d, _)| *d)
            .or_else(|| self.datas.iter().find(|(_, d)| d.ty == ty).map(|(n, _)| *n));
        if let Some(dname) = dname {
            if let Some(d) = self.find_data(dname) {
                let members: Vec<FieldRef> = match d.node {
                    ItemRef::Struct(h) => h.get(self.ast).fields.clone(),
                    _ => Vec::new(),
                };
                // a host struct crosses by construction — its fields
                // carry no dial, so `forces_pub` is the row's answer
                // (the same branch the collection stamps)
                let host =
                    matches!(d.node, ItemRef::Struct(h) if h.get(self.ast).linkage().forces_pub());
                let fvis = members
                    .iter()
                    .find_map(|&f| {
                        let FieldRef::Field(fh) = f else {
                            return None;
                        };
                        let fd = fh.get(self.ast);
                        (fd.name.ident == name).then_some(if host {
                            Some(Vis::Pub)
                        } else {
                            fd.vis()
                        })
                    })
                    .flatten();
                return self.member_vis_err(dname, d.node.span(self.ast), name, fvis);
            }
            // `inst_data` names a FOREIGN decl (a mirror instantiation):
            // no body in this unit — the carried dial answers below
        }
        self.carried_field_vis_err(ty, name)
    }

    /// The field gate's carried half: `ty`'s row answers from the
    /// surface-carried descriptor (see [`Ctx::field_vis_err`]). A field
    /// this unit never declared takes the declaring package from the
    /// binding ledger (`extern_origins`, the mirror's `owner_of_data`
    /// fallback). `None` = visible.
    fn carried_field_vis_err(&self, ty: TypeId, name: IdentId) -> Option<String> {
        let TyKind::Data { fields } = self.types.kind(ty) else {
            return None;
        };
        let fvis = fields.iter().find(|f| f.name == name)?.vis;
        if fvis == FieldVis::Pub {
            return None;
        }
        let dname = self
            .inst_data
            .get(&ty)
            .map(|(d, _)| *d)
            .unwrap_or_else(|| self.types.type_at(ty).name);
        // the origin ledger spells the mount key (`name@hash` in the
        // linked flows); the diagnostic names the package
        let origin = self
            .extern_origins
            .get(&dname)
            .cloned()
            .unwrap_or_else(|| self.owner_of_data(dname));
        let origin = origin
            .rsplit_once('@')
            .map(|(name, _)| name)
            .unwrap_or(&origin);
        Some(format!(
            "`{}.{}` — {}",
            self.name(dname),
            self.name(name),
            self.carried_vis_hint(name, origin, fvis)
        ))
    }

    /// The crossing-fix hint for a CARRIED field's dial: each tier
    /// names the dial, the package that holds it, and the one widening
    /// that crosses — `pub` (the [`Ctx::vis_hint`] conventions, the
    /// package speaking where a module would).
    fn carried_vis_hint(&self, name: IdentId, origin: &str, vis: FieldVis) -> String {
        let n = self.name(name);
        match vis {
            FieldVis::Private => format!(
                "`{n}` is private to package `{origin}` — declare it `pub` to cross"
            ),
            FieldVis::Pkg => format!(
                "`{n}` is `pub(pkg)` — visible only inside package `{origin}`; declare it `pub` to cross"
            ),
            FieldVis::Super => format!(
                "`{n}` is `pub(super)` — visible only in its parent module's subtree inside package `{origin}`; declare it `pub` to cross"
            ),
            // the gate refuses only non-Pub dials; Pub never reaches here
            FieldVis::Pub => String::new(),
        }
    }

    /// Use another module's type descriptors so `(scope, local)` ids
    /// resolve for typechecking and layout. Descriptor and
    /// field names re-intern from the exporter's interner into this
    /// module's — name ids are only comparable within one interner
    /// (well-known ids pass through: they mean the same name everywhere).
    /// `tmap` maps the exporter's interface-table indices to THIS module's
    /// interface ids: interface-typed descriptors (`[interface] Shape`) carried
    /// across must name the interface here.
    pub fn use_types(
        &mut self,
        descs: Vec<RutType>,
        names: &Interner,
        blocks: &[(rut_core::ScopeId, u32)],
        tmap: &std::collections::HashMap<u32, u32>,
    ) {
        let mut map: std::collections::HashMap<IdentId, IdentId> = std::collections::HashMap::new();
        let mut re = |interner: &mut Interner, id: IdentId| -> IdentId {
            if id.0 < names.well_known_len() {
                return id;
            }
            *map.entry(id)
                .or_insert_with(|| interner.intern(names.name(id)))
        };
        let descs = descs
            .into_iter()
            .map(|mut d| {
                d.name = re(&mut self.interner, d.name);
                match &mut d.kind {
                    TyKind::Data { fields } => {
                        for f in fields {
                            f.name = re(&mut self.interner, f.name);
                        }
                    }
                    TyKind::Enum { members } => {
                        for (n, _) in members.iter_mut() {
                            *n = re(&mut self.interner, *n);
                        }
                    }
                    TyKind::IfaceObj { iface_id } => {
                        if let Some(&g) = tmap.get(iface_id) {
                            *iface_id = g;
                        }
                    }
                    _ => {}
                }
                d
            })
            .collect();
        self.types.use_block(descs, blocks);
    }

    /// The request seeds' requester rows, re-interned through
    /// `source` into THIS unit's interner — without appending. The
    /// attach side merges every seed group's rows into ONE run per
    /// scope (two requesters' rows share a scope — the structs of a
    /// common dependency — and a second base registration would strand
    /// the first group's ids), then appends once.
    pub fn stage_seed_rows(
        &mut self,
        rows: Vec<((rut_core::ScopeId, u32), RutType)>,
        source: &Interner,
    ) -> Vec<((rut_core::ScopeId, u32), RutType)> {
        let mut map: std::collections::HashMap<IdentId, IdentId> = std::collections::HashMap::new();
        let mut re = |interner: &mut Interner, id: IdentId| -> IdentId {
            if id.0 < source.well_known_len() {
                return id;
            }
            *map.entry(id)
                .or_insert_with(|| interner.intern(source.name(id)))
        };
        rows.into_iter()
            .map(|(key, mut d)| {
                d.name = re(&mut self.interner, d.name);
                match &mut d.kind {
                    TyKind::Data { fields } => {
                        for f in fields {
                            f.name = re(&mut self.interner, f.name);
                        }
                    }
                    TyKind::Enum { members } => {
                        for (n, _) in members.iter_mut() {
                            *n = re(&mut self.interner, *n);
                        }
                    }
                    _ => {}
                }
                (key, d)
            })
            .collect()
    }

    /// [`Self::use_staged_seed_rows`] for rows already re-interned into
    /// this unit's interner ([`Self::stage_seed_rows`]): append +
    /// register, no re-mapping pass.
    pub fn use_staged_seed_rows(
        &mut self,
        descs: Vec<RutType>,
        blocks: &[(rut_core::ScopeId, u32)],
    ) {
        self.types.use_seed_rows(descs, blocks);
    }

    pub fn err(&mut self, span: Span, msg: impl Into<String>) {
        self.diags.push(Diag::new(span, msg));
    }

    /// The poisoned-binding check: `true` when `name` names a binding
    /// whose `let` statement failed. The use site fails SILENTLY — the
    /// real cause is already on the diag list, and a second diagnostic
    /// ("unknown name") would read as a false error for a name the
    /// programmer plainly declared.
    pub fn poisoned(&self, name: rut_core::IdentId) -> bool {
        self.poisoned.contains(&name)
    }

    /// The crossing rule: what an `entry fn` signature may
    /// carry. Primitives, `str`, `nil`, `bytes` (the binary buffer),
    /// `?T` over crossable, anonymous tuples of crossable types — and
    /// `Opaque`, the host-held box: the ONE cell shape an embedder may
    /// keep and pass back. Every other cell (`TodoList`, `Vec<Todo>`,
    /// a trait object, `Vec<u8>` itself, …) stays inside the VM.
    pub fn crosses_boundary(&self, ty: TypeId) -> bool {
        self.types.crosses_boundary(&self.interner, ty)
    }

    /// Compile-time enforcement of the crossing rule on every `entry fn`
    ///: a bad surface is a source diagnostic with span and
    /// parameter name — never a runtime "cannot call" surprise.
    pub fn check_entries(&mut self) {
        // THE ENTRY GATE (conservative on NAME, not count): the host
        // calls entry fns BY NAME, so one program may spell many
        // differently-named entries (the digest examples' dispatcher
        // surface) — but a NAME spelled by two sibling modules'
        // entries is ambiguous. Every second spelling of an entry
        // NAME errors at its own span, citing the first's module.
        // While the compile-key boundary holds, this gate is
        // REDUNDANT with the conservative cross-module fn gate
        // (collect's pass-2 fn arm): two sibling `entry fn main`s
        // already produce that gate's "duplicate fn `main`" beside
        // this one's "duplicate `entry fn` `main`". It becomes the
        // sole refusal for the shape exactly when that boundary
        // opens (the fn keys carry their module).
        let mut seen: std::collections::HashMap<IdentId, (String, Span)> =
            std::collections::HashMap::new();
        let entries: Vec<(IdentId, Handle<FnNode>)> = self.entry_nodes.clone();
        for (name, node) in entries {
            let sp = node.span(self.ast);
            let home = self.mod_of(sp).to_string();
            match seen.get(&name).cloned() {
                Some((first_mod, _)) => self.err(
                    sp,
                    format!(
                        "duplicate `entry fn` `{}` — the entry fn in module `{}` ({}) already spells it; the host calls entry fns by name",
                        self.name(name),
                        first_mod,
                        self.mods.display(&first_mod),
                    ),
                ),
                None => {
                    seen.insert(name, (home, sp));
                }
            }
        }
        let entries = self.entries.clone();
        for name in entries {
            let Some((_, node)) = self.fn_nodes.iter().find(|(n, _)| *n == name).cloned() else {
                continue;
            };
            // the entry's signature resolves in its own module
            self.cur_mod = self.mod_of(node.span(self.ast)).to_string();
            let fd = node.get(self.ast).clone();
            let fname = self.name(name).to_string();
            if !fd.generics.is_empty() {
                self.err(
                    node.span(self.ast),
                    format!(
                        "`entry fn {fname}` cannot be generic — the published signature is one concrete shape"
                    ),
                );
                // the refusal poisons what it refuses: the body's
                // generics can never bind at root time (subst is empty),
                // so compiling it as a root is noise by construction —
                // the name leaves the entry list and rides nothing
                // downstream. The SIGNATURE refusals below do NOT
                // poison: a bad param/ret type leaves the body
                // compilable and its true diags landing (phase 3's law,
                // pinned in diag_once.rs).
                self.entries.retain(|&n| n != name);
                continue;
            }
            for p in &fd.params {
                let ParamRef::Param(pd) = *p else {
                    continue;
                };
                let Some(t) = pd.get(self.ast).ty else {
                    continue;
                };
                let ty = self.resolve_sig_ty(t, &[], None);
                // the quiet-audit law: a failing signature already
                // diagnosed at resolution — the crossing verdict on the
                // poison row would read as a false second error
                if self.ty_is_err(ty) {
                    continue;
                }
                if !self.crosses_boundary(ty) {
                    self.err(
                        p.span(self.ast),
                        format!(
                            "`entry fn {fname}`: parameter `{}` is `{}` — only primitives, `str`, `nil`, `bytes`, `?T` over those, anonymous tuples of crossable types, and `opaque` cross the host boundary",
                            self.name(pd.get(self.ast).name.ident),
                            self.type_name(ty)
                        ),
                    );
                }
            }
            if let Some(r) = fd.ret {
                let ty = self.resolve_sig_ty(r, &[], None);
                // the quiet-audit law (see the param lane): the poison
                // signature skips the crossing verdict
                if self.ty_is_err(ty) {
                    continue;
                }
                if !self.crosses_boundary(ty) {
                    self.err(
                        r.span(self.ast),
                        format!(
                            "`entry fn {fname}` returns `{}` — only primitives, `str`, `nil`, `bytes`, `?T` over those, anonymous tuples of crossable types, and `opaque` cross the host boundary",
                            self.type_name(ty)
                        ),
                    );
                }
            }
        }
    }

    pub fn name(&self, id: IdentId) -> &str {
        self.interner.name(id)
    }

    // ---- the param lane's v1-parity accessors ----
    // v2 params are SLOTS (`ParamRef`); the v1 `MemberKind::Param(..)` /
    // `MemberKind::SelfParam(..)` matches restated as two questions.

    /// A param slot's annotation node — `Some` only for a named
    /// `Param` that spells a type.
    pub(crate) fn param_ty(&self, p: ParamRef) -> Option<TyRef> {
        match p {
            ParamRef::Param(h) => h.get(self.ast).ty,
            _ => None,
        }
    }

    /// A param slot's `self`-ness — `true` for a `self` receiver,
    /// `false` for anything else.
    pub(crate) fn is_self_param(&self, p: ParamRef) -> bool {
        matches!(p, ParamRef::SelfParam(_))
    }

    /// A type's display name — synthesized instantiation names resolve
    /// through the Ctx's interner (the AST's copy predates them).
    pub fn type_name(&self, id: TypeId) -> &str {
        self.interner.name(self.types.type_at(id).name)
    }

    /// Intern a synthesized name (type instantiations, trait shapes).
    /// Source identifiers are interned by the parser — never call this
    /// for them.
    pub fn intern(&mut self, s: &str) -> IdentId {
        self.interner.intern(s)
    }

    /// look a name up in the interner
    pub fn lookup_name(&self, s: &str) -> Option<IdentId> {
        self.interner.lookup(s)
    }

    pub fn find_enum(&self, name: IdentId) -> Option<&EnumDecl> {
        self.enums.iter().find(|(n, _)| *n == name).map(|(_, d)| d)
    }
    /// Is this type the poison row (`TyKind::Err`)? A failing type
    /// resolution answers `TY_ERR` beside its diagnostic, so the cause
    /// is ALWAYS already on the diag list when this answers true — the
    /// quiet-audit law: every later lane that consults the type stays
    /// SILENT (a second diagnostic touching an Err would read as a
    /// false error, the poisoned-names law mirrored for types).
    pub fn ty_is_err(&self, t: TypeId) -> bool {
        matches!(self.types.kind(t), TyKind::Err)
    }

    /// Is this type a generic parameter's placeholder row (the
    /// `#<param>` template law)? The engine's own `#frame@`/`#s` rows
    /// are excluded — they are minted values, never deferred
    /// instantiations.
    pub fn ty_is_placeholder(&self, t: TypeId) -> bool {
        use rut_core::async_frame::{CKPT_PREFIX, FRAME_PREFIX, HOST_FRAME_PREFIX};
        let Some(row) = self.types.types.get(self.types.dense(t) as usize) else {
            return false;
        };
        let name = self.interner.name(row.name);
        name.starts_with('#')
            && !name.starts_with(FRAME_PREFIX)
            && !name.starts_with(HOST_FRAME_PREFIX)
            && !name.starts_with(CKPT_PREFIX)
    }

    /// Do `a` and `b` spell the SAME type? Identity by id, else by the
    /// row's own spelling — the name plus the kind's STRUCTURE, each
    /// leaf spelled recursively (the layout law the verifier speaks for
    /// cross-unit rows). Two minted rows of one spelling are ONE type;
    /// the template window's several envs mint exactly this pair (the
    /// placeholder leaves dedup by name unless an env minted its own
    /// row of the same text).
    pub fn spells_same(&self, a: TypeId, b: TypeId) -> bool {
        if a == b {
            return true;
        }
        if a == u32::MAX || b == u32::MAX {
            return false;
        }
        self.type_name(a) == self.type_name(b) && self.kind_spell(a) == self.kind_spell(b)
    }

    /// A type's kind as a recursively-spelled key (leaf type ids spell
    /// through their own names — see [`Ctx::spells_same`]).
    fn kind_spell(&self, t: TypeId) -> String {
        match self.types.kind(t) {
            TyKind::Data { fields } => format!(
                "({})",
                fields
                    .iter()
                    .map(|f| format!("{}:{}", self.name(f.name), self.kind_spell(f.ty)))
                    .collect::<Vec<_>>()
                    .join(",")
            ),
            TyKind::Opt { elem } => format!("?{}", self.kind_spell(*elem)),
            TyKind::Array { elem } => format!("[]{}", self.kind_spell(*elem)),
            TyKind::Map { key, val } => {
                format!("map<{},{}>", self.kind_spell(*key), self.kind_spell(*val))
            }
            TyKind::Fn { params, ret } => format!(
                "fn({}) -> {}",
                params
                    .iter()
                    .map(|&p| self.kind_spell(p))
                    .collect::<Vec<_>>()
                    .join(","),
                self.kind_spell(*ret)
            ),
            _ => self.type_name(t).to_string(),
        }
    }

    /// Is `t` one of the CURRENT template window's placeholder rows?
    /// True only inside the template pass (v22) — a bound-member call on
    /// such a row mints a stub instead of resolving.
    pub fn is_template_param(&self, t: TypeId) -> bool {
        self.template_params.iter().any(|(_, row)| *row == t)
    }

    /// Mint a bodyless bound-member stub (the template window's
    /// placeholder call): a FuncCode with no body and no host — the
    /// stub shape the mirror law already uses — recorded for the
    /// wire's `TemplateRow`. The link-side materialization resolves the
    /// stub against the concrete argument's own inherent surface.
    pub fn mint_member_stub(
        &mut self,
        param: TypeId,
        member: IdentId,
        params: Vec<TypeId>,
        ret: TypeId,
        is_method: bool,
    ) -> u32 {
        let pname = self
            .template_params
            .iter()
            .find(|(_, row)| *row == param)
            .map(|(n, _)| self.name(*n).to_string())
            .unwrap_or_default();
        let fname = self.intern(&format!("#{pname}.${}", self.name(member)));
        let fid = self.funcs.len() as u32;
        self.funcs.push(FuncCode {
            name: fname,
            params,
            ret,
            is_method,
            n_captures: 0,
            regs: vec![],
            argv: vec![],
            labels: vec![],
            code: vec![],
            spans: vec![],
            pos: vec![],
            host_id: None,
        });
        self.member_stubs.push((fid, param, member));
        fid
    }

    /// Register `concrete` in `inst_data` when it spells a LOCAL
    /// generic struct's instantiation (`JsonArr<Row>`) whose row arrived
    /// carried (the seed block's dedup) and no value use has minted the
    /// inst row yet. A no-op for every other shape.
    pub fn ensure_local_inst_row(&mut self, concrete: TypeId) {
        if self.inst_data.contains_key(&concrete) {
            return;
        }

        let name = self.types.type_at(concrete).name;
        let text = self.interner.name(name).to_string();
        let Some((head, args_text)) = text.split_once('<') else {
            return;
        };
        let Some(args_text) = args_text.strip_suffix('>') else {
            return;
        };
        let head_id = self.intern(head);
        let Some(d) = self.find_data(head_id) else {
            return;
        };
        if d.generics.is_empty() {
            return;
        }
        // the argument list splits at TOP-LEVEL commas only — a tuple
        // argument's comma is not a separator (`Mutation<str, (str, str)>`
        // is two arguments; the seed-scan arm's own law). A bare
        // depth-`<`/`>` split reads three and strands the row unbound —
        // the admit then misses the member set that the local mint
        // carries.
        let cargs = collect::split_top_commas(args_text);
        if cargs.len() != d.generics.len() {
            return;
        }
        let mut ok = true;
        let mut args = Vec::new();
        for at in &cargs {
            let resolved = self
                .interner
                .lookup(at)
                .and_then(|iid| self.types.dense_id_of_name(iid))
                .or_else(|| self.synth_text_type(at));
            match resolved {
                Some(a) => args.push(a),
                None => {
                    ok = false;
                    break;
                }
            }
        }
        if !ok {
            return;
        }
        // the carried row IS the instantiation — register it directly
        // (mk_data_inst would mint a second row; the seed-scan's own
        // law, the used-generic arm's shape)
        self.inst_data.entry(concrete).or_insert((head_id, args));
    }

    /// Synthesize a type from its row-name spelling when no row named
    /// `text` is interned (`?X`, `(A, B)` — the structural shapes the
    /// seed rows' NAMES spell). `None` when the shape's leaves don't
    /// resolve here.
    pub fn synth_text_type(&mut self, text: &str) -> Option<TypeId> {
        if let Some(bare) = text.strip_prefix('?') {
            let e = self
                .interner
                .lookup(bare)
                .and_then(|iid| self.types.dense_id_of_name(iid))
                .or_else(|| self.synth_text_type(bare))?;
            return Some(self.mk_opt(e));
        }
        if text.starts_with('(') && text.ends_with(')') {
            let inner = &text[1..text.len() - 1];
            let mut parts = Vec::new();
            let mut depth = 0usize;
            let mut cur = String::new();
            for ch in inner.chars() {
                match ch {
                    '<' | '(' => {
                        depth += 1;
                        cur.push(ch);
                    }
                    '>' | ')' => {
                        depth = depth.saturating_sub(1);
                        cur.push(ch);
                    }
                    ',' if depth == 0 => {
                        parts.push(cur.trim().to_string());
                        cur = String::new();
                    }
                    _ => cur.push(ch),
                }
            }
            if !cur.trim().is_empty() {
                parts.push(cur.trim().to_string());
            }
            let mut etys = Vec::new();
            for p in &parts {
                let r = self
                    .interner
                    .lookup(p)
                    .and_then(|iid| self.types.dense_id_of_name(iid))
                    .or_else(|| self.synth_text_type(p))?;
                etys.push(r);
            }
            return Some(self.mk_tuple(etys));
        }
        None
    }

    pub fn find_data(&self, name: IdentId) -> Option<&DataDecl> {
        self.datas.iter().find(|(n, _)| *n == name).map(|(_, d)| d)
    }
    pub fn find_iface(&self, name: IdentId) -> Option<&IfaceDeclInfo> {
        self.iface_decls
            .iter()
            .find(|(n, _)| *n == name)
            .map(|(_, d)| d)
    }
    pub fn find_alias(&self, name: IdentId) -> Option<&AliasDecl> {
        self.aliases.iter().find(|a| a.name == name)
    }

    /// this unit's own pkg spec. Every definition in the unit is the
    /// unit's own — the orphan rule's locality input, trivial since
    /// splicing retired.
    /// The pkg that owns `decl`'s instantiations: instantiation happens
    /// where the body lives. Every own decl's bodies live in this unit,
    /// a linked generic's in its exporter — the ledger key's owner
    /// anchor.
    pub fn owner_of_data(&self, decl: IdentId) -> String {
        self.decl_owner
            .get(&decl)
            .cloned()
            .unwrap_or_else(|| self.own_spec.clone())
    }

    /// Route an instantiation request to its declaring package
    /// (deduplicated — one request per `owner + decl + args`).
    pub fn request_inst(&mut self, owner: String, decl: IdentId, args: Vec<TypeId>) {
        let key = (
            owner.clone(),
            self.name(decl).to_string(),
            args.clone(),
            String::new(),
        );
        if self.requests_seen.insert(key) {
            self.inst_requests.push(InstRequest {
                owner,
                decl,
                args,
                methods: vec![],
                is_fn: false,
            });
        }
    }

    /// Route a mirrored METHOD body request (the linkable-structs
    /// phase): the mirror stub's instantiation + the method whose body
    /// must exist in the owner. Dedup per `owner + decl + args +
    /// method`; several methods on one instantiation ride as several
    /// rows that the owner merges.
    pub fn request_inst_method(
        &mut self,
        owner: String,
        decl: IdentId,
        args: Vec<TypeId>,
        method: IdentId,
    ) {
        let key = (
            owner.clone(),
            self.name(decl).to_string(),
            args.clone(),
            self.name(method).to_string(),
        );
        if self.requests_seen.insert(key) {
            self.inst_requests.push(InstRequest {
                owner,
                decl,
                args,
                methods: vec![method],
                is_fn: false,
            });
        }
    }

    /// Route a mirrored GENERIC FN body request (the linkable-structs
    /// phase): `name` is the fn, `args` its type arguments in the
    /// consumer's space (the seed block carries their rows to the
    /// owner, so the ids spell identically there).
    pub fn request_generic_fn_body(&mut self, owner: String, name: IdentId, args: Vec<TypeId>) {
        let key = (
            owner.clone(),
            format!("fn:{}", self.name(name)),
            args.clone(),
            String::new(),
        );
        if self.requests_seen.insert(key) {
            self.inst_requests.push(InstRequest {
                owner,
                decl: name,
                args,
                methods: vec![],
                is_fn: true,
            });
        }
    }

    /// Do two type ids spell the SAME owner-anchored instantiation?
    /// Every unit lays its own mirror row for a foreign instantiation —
    /// distinct ids pre-link, one row at link. The checker's
    /// identity-sensitive comparisons read the ledger: same
    /// `(owner, decl, args)` key, same type. A row this unit only
    /// REGISTERED (a linked dep's returned instantiation) carries no
    /// ledger row — its display name is its identity here, the same
    /// spelling the ledger's rows were built with.
    pub fn same_instantiation(&self, a: TypeId, b: TypeId) -> bool {
        if a == b {
            return true;
        }
        // the ledger row is the identity: compare the canonical
        // `(owner, decl, args)` key, and compare the ARGS STRUCTURALLY —
        // a name-text key collapses `?T` into `T` (a boot optional's row
        // is named after its element), which would make
        // `Future<(u32, ?str)>` and `Future<(u32, str)>` one row.
        let row_of = |ty: TypeId| self.ledger_types.iter().find(|r| r.ty == ty);
        let name_only =
            |t: TypeId| matches!(self.types.kind(t), TyKind::Data { fields } if fields.is_empty());
        let arg_eq = |x: TypeId, y: TypeId| {
            x == y
                || self.spells_same(x, y)
                // a carried row may be NAME-ONLY (its field list did not
                // cross) — the structural spelling is all there is
                || (self.type_name(x) == self.type_name(y)
                    && (name_only(x) || name_only(y)))
        };
        if let (Some(ra), Some(rb)) = (row_of(a), row_of(b)) {
            return self.name(ra.owner) == self.name(rb.owner)
                && self.name(ra.decl) == self.name(rb.decl)
                && ra.args.len() == rb.args.len()
                && ra
                    .args
                    .iter()
                    .zip(rb.args.iter())
                    .all(|(x, y)| arg_eq(*x, *y));
        }
        // a row this unit only REGISTERED (a linked dep's returned
        // instantiation) carries no ledger row — its display name is its
        // identity here, the same spelling the ledger's rows were built
        // with.
        let key_of = |ty: TypeId| -> Option<String> {
            let name = self.type_name(ty).to_string();
            name.contains('<').then_some(name)
        };
        match (key_of(a), key_of(b)) {
            (Some(ka), Some(kb)) => ka == kb,
            _ => false,
        }
    }

    /// Settle an alias's target (pass 1b): each member must
    /// resolve as a type or trait — located early errors; forward refs
    /// are legal, a cycle (`type A = B; type B = A;`) diagnoses at the
    /// re-entered alias. The target resolves HERE, at the declaration —
    /// used or not (`type Foo = NotAType;` diagnoses even in a dead
    /// program); there is no deferring alias path.
    pub(crate) fn validate_alias(&mut self, name: IdentId) {
        let Some(idx) = self.aliases.iter().position(|a| a.name == name) else {
            return;
        };
        match self.aliases[idx].resolved {
            Some(AliasTarget::Pending) => {
                let sp = self.aliases[idx].node.span(self.ast);
                let n = self.aliases[idx].name;
                self.err(
                    sp,
                    format!(
                        "recursive type alias `{}` — an alias chain must end at a real type",
                        self.name(n)
                    ),
                );
                self.aliases[idx].resolved = Some(AliasTarget::Error);
                return;
            }
            Some(_) => return,
            None => {}
        }
        self.aliases[idx].resolved = Some(AliasTarget::Pending);
        let target = self.aliases[idx].target;
        match target {
            TyRef::Union(h) => {
                // a union alias: every member must resolve (as a type or
                // trait); the union itself never becomes a value type
                for e in h.get(self.ast).elems.clone() {
                    self.resolve_type(e, &[]);
                }
                if matches!(self.aliases[idx].resolved, Some(AliasTarget::Pending)) {
                    self.aliases[idx].resolved = Some(AliasTarget::Union);
                }
            }
            _ => {
                let t = self.resolve_type(target, &[]);
                if matches!(self.aliases[idx].resolved, Some(AliasTarget::Pending)) {
                    self.aliases[idx].resolved = Some(AliasTarget::Ty(t));
                }
            }
        }
    }

    /// Single-target aliases as export rows: the alias name
    /// binds the TARGET's id, so importers need zero changes —
    /// cross-module transparency by construction. Union aliases are
    /// module-local, never exported.
    pub fn alias_exports(&self) -> Vec<(IdentId, TypeId)> {
        self.aliases
            .iter()
            .filter_map(|a| match a.resolved {
                Some(AliasTarget::Ty(t)) => Some((a.name, t)),
                _ => None,
            })
            .collect()
    }

    pub fn find_module_const(&self, name: IdentId) -> Option<&ModuleConstRow> {
        self.module_consts.iter().find(|(n, ..)| *n == name)
    }
    pub fn find_free_fn(&self, name: IdentId) -> bool {
        self.fn_index.contains(&name)
    }
    pub fn iface_id_of(&self, name: IdentId) -> Option<u32> {
        // a generic trait has no uninstantiated id (`u32::MAX` sentinel)
        if let Some(t) = self.find_iface(name) {
            return (t.id != u32::MAX).then_some(t.id);
        }
        // a used module's exported trait — the name is
        // bound only when the module used it (the gate)
        self.extern_iface_decls.get(&name).map(|t| t.id)
    }
    pub fn iface_by_id(&self, id: u32) -> &IfaceDesc {
        &self.ifaces[id as usize]
    }
    /// Resolve a signature type under `env`, with `self_ty` spelling the
    /// method's `Self` (the declaring type inside a type body). Bare
    /// `Self` outside a type body is the caller's diagnostic. The driver's
    /// surface build resolves exported methods' template signatures
    /// through this (the `#<param>` placeholder env).
    ///
    /// A signature resolves once per fn: the same annotation node under
    /// the same substitution, `Self`, and module is the same question,
    /// so the answer is remembered and every consumer (the dead-roots
    /// box question, the body compile, a call site's expected types)
    /// reads it. A failed spelling then diagnoses once at its
    /// declaration, never once per lane.
    ///
    /// An annotation that names no env ident is ENV-INDEPENDENT: the
    /// substitution cannot rebind any name it spells, so it resolves
    /// identically under every env — its key carries the EMPTY env and
    /// the partial-env read and the completed-env read are one question.
    pub fn resolve_sig_ty(
        &mut self,
        node: TyRef,
        env: &[(IdentId, TypeId)],
        self_ty: Option<TypeId>,
    ) -> TypeId {
        // an annotation that names no env ident is ENV-INDEPENDENT: keyed
        // once, answered once — the partial-env read and the completed-env
        // read are one question
        let key_env: Vec<(IdentId, TypeId)> = if self.mentions_any(node, env) {
            env.to_vec()
        } else {
            Vec::new()
        };
        let key = (node.any(), key_env, self_ty, self.cur_mod.clone());
        if let Some(&t) = self.sig_memo.get(&key) {
            return t;
        }
        let t = self.resolve_sig_ty_deep(node, env, self_ty);
        self.sig_memo.insert(key, t);
        t
    }

    /// Does the annotation subtree name any of the env's idents? The
    /// env's idents are exactly the names the substitution could
    /// rebind; a leaf that spells none of them resolves identically
    /// under any env. The walk covers the annotation's own names only
    /// (annotation nodes are tiny): path segments, their generic
    /// arguments, and the structural containers.
    fn mentions_any(&self, node: TyRef, env: &[(IdentId, TypeId)]) -> bool {
        match node {
            TyRef::Path(h) => h.get(self.ast).segs.iter().any(|seg| {
                env.iter().any(|(g, _)| *g == seg.name.ident)
                    || seg.generics.iter().any(|g| self.mentions_any(*g, env))
            }),
            TyRef::Self_(_) | TyRef::Error(_) => false,
            TyRef::Fn(h) => {
                let n = h.get(self.ast);
                n.params.iter().any(|p| self.mentions_any(*p, env)) || self.mentions_any(n.ret, env)
            }
            TyRef::Opt(h) => self.mentions_any(h.get(self.ast).inner, env),
            TyRef::Array(h) => self.mentions_any(h.get(self.ast).elem, env),
            TyRef::Tuple(h) => h
                .get(self.ast)
                .elems
                .iter()
                .any(|e| self.mentions_any(*e, env)),
            TyRef::Union(h) => h
                .get(self.ast)
                .elems
                .iter()
                .any(|e| self.mentions_any(*e, env)),
            TyRef::Typeof(h) => {
                // the operand names a decl: a path's segments (and their
                // generic arguments) are what could rebind; any other
                // shape diagnoses at resolution — stay env-dependent
                match h.get(self.ast).expr {
                    ExprRef::Path(ph) => ph.get(self.ast).segs.iter().any(|seg| {
                        env.iter().any(|(g, _)| *g == seg.name.ident)
                            || seg.generics.iter().any(|g| self.mentions_any(*g, env))
                    }),
                    _ => true,
                }
            }
        }
    }

    /// Signature resolution with `Self` handled at ANY structural depth —
    /// `fn decode(r) -> (?Self, ?E)` spells Self inside a PAIR (the
    /// rut-json batch phase 1, gap 2's signature half). Bare `Self`
    /// binds `self_ty`; structure (`?`, tuples, arrays) recurses; leaves
    /// fall through to the ordinary resolver.
    pub(crate) fn resolve_sig_ty_deep(
        &mut self,
        node: TyRef,
        env: &[(IdentId, TypeId)],
        self_ty: Option<TypeId>,
    ) -> TypeId {
        let is_self = |segs: &[rut_ast::PathSeg]| {
            segs.len() == 1 && segs[0].generics.is_empty() && segs[0].name.ident == sym::SELF_TY
        };
        match node {
            TyRef::Self_(_) => {
                if let Some(t) = self_ty {
                    return t;
                }
            }
            TyRef::Path(h) if is_self(&h.get(self.ast).segs) => {
                if let Some(t) = self_ty {
                    return t;
                }
            }
            TyRef::Opt(h) => {
                let inner = h.get(self.ast).inner;
                let inner_self = match inner {
                    TyRef::Self_(_) => true,
                    TyRef::Path(ih) => is_self(&ih.get(self.ast).segs),
                    _ => false,
                };
                if inner_self {
                    if let Some(t) = self_ty {
                        return self.mk_opt(t);
                    }
                }
                let elem = self.resolve_sig_ty_deep(inner, env, self_ty);
                return self.mk_opt(elem);
            }
            TyRef::Tuple(h) => {
                let mut etys = Vec::new();
                for e in h.get(self.ast).elems.clone() {
                    etys.push(self.resolve_sig_ty_deep(e, env, self_ty));
                }
                return self.mk_tuple(etys);
            }
            TyRef::Array(h) => {
                let et = self.resolve_sig_ty_deep(h.get(self.ast).elem, env, self_ty);
                return self.mk_array(et);
            }
            TyRef::Typeof(h) => {
                // the vocabulary law: `typeof e`'s operand is
                // type-checked but never evaluated — the answer is the
                // operand's own type under this env (generic bodies
                // substitute per instantiation through `env`)
                let (e, sp) = {
                    let n = h.get(self.ast);
                    (n.expr, n.span)
                };
                return self.typeof_operand_ty(e, env, sp);
            }
            _ => {}
        }
        self.resolve_type(node, env)
    }

    // ---- the typeof vocabulary ----

    /// `typeof e`'s one answer: the operand NAMES a decl and the
    /// decl's own type (under the current env) is the answer — a
    /// single name (a fn value, a module const), a member path
    /// (`Point::new`, `Color::Red`), or a qualified decl path
    /// (`layout::LIMIT`). Every door here is a read: nothing emits,
    /// nothing runs. Anything that would compute (a call, a lambda, an
    /// operator) diagnoses — the operand names, it never evaluates.
    pub(crate) fn typeof_operand_ty(
        &mut self,
        expr: ExprRef,
        env: &[(IdentId, TypeId)],
        sp: Span,
    ) -> TypeId {
        let ExprRef::Path(ph) = expr else {
            self.err(
                sp,
                "`typeof` names a decl — its operand is a name or a member path \
                 (`typeof f`, `typeof Point::new`), never something that runs",
            );
            return TY_ERR;
        };
        let segs = ph.get(self.ast).segs.clone();
        // the leaf's own type arguments are a call-site shape, not a
        // name (`Vec<i64>` is a type spelling)
        if segs.last().is_some_and(|s| !s.generics.is_empty()) {
            self.err(
                sp,
                "`typeof` names a decl — its operand spells no type arguments",
            );
            return TY_ERR;
        }
        match segs.len() {
            1 => self.typeof_name(&segs[0], env, sp),
            _ => self.typeof_path(&segs, env, sp),
        }
    }

    /// one bare name: the current module's fn value or const, the
    /// own-package use binding between, then the imported fn/const —
    /// the same doors the value path reads, minus the value's mint.
    fn typeof_name(&mut self, seg: &PathSeg, env: &[(IdentId, TypeId)], sp: Span) -> TypeId {
        let name = seg.name.ident;
        let n = self.name(name).to_string();
        // the enclosing unit's fn
        if self.fn_is_here(name) {
            let fnode = self
                .fn_nodes
                .iter()
                .find(|(nm, _)| *nm == name)
                .map(|(_, nd)| *nd)
                .expect("fn_is_here answered");
            return self.typeof_fn_value(name, fnode, sp);
        }
        // an own-package use binding: the TARGET module's fn or const
        // (the crossing predicate gates)
        if let Some(target) = self.own_use_target(name) {
            if let Some(fnode) = self.fn_in(&target, name) {
                let from = self.cur_mod.clone();
                let vis = fnode.get(self.ast).vis();
                if !self.vis_crosses(&from, &target, vis) {
                    self.err(
                        sp,
                        format!(
                            "`{target}::{n}` — {}",
                            self.vis_hint(name, &from, &target, vis)
                        ),
                    );
                    return TY_ERR;
                }
                return self.typeof_fn_value(name, fnode, sp);
            }
            if let Some((_, ty_node, _, lvis)) = self.const_in(&target, name) {
                let from = self.cur_mod.clone();
                if !self.vis_crosses(&from, &target, lvis) {
                    self.err(
                        sp,
                        format!(
                            "`{target}::{n}` — {}",
                            self.vis_hint(name, &from, &target, lvis)
                        ),
                    );
                    return TY_ERR;
                }
                return ty_node
                    .map(|t| self.resolve_sig_ty_deep(t, env, None))
                    .unwrap_or(TY_I32);
            }
        }
        // an imported fn: the exporter's own signature
        if let Some(ef) = self.extern_fn(name).cloned() {
            if ef.is_async {
                self.err(
                    sp,
                    format!("`{n}` is async — async fns have no value in this build"),
                );
                return TY_ERR;
            }
            return self.mk_fn_ty(ef.params, ef.ret);
        }
        // a used GENERIC fn has no monomorphic value (the value lane's
        // refusal, spelled for the annotation)
        if self.extern_generic_fn(name).is_some() {
            self.err(
                sp,
                format!("`{n}` is generic — generic fns have no value without type arguments"),
            );
            return TY_ERR;
        }
        // the module's own const (a bare name resolves in the current
        // module only — a sibling's name diagnoses with its home)
        if let Some((_, ty_node, init, _)) = self.find_module_const(name).cloned() {
            let home = self.mod_of(init.span(self.ast));
            if home != self.cur_mod {
                let q = home.replace('/', "::");
                self.err(
                    sp,
                    format!(
                        "`{n}` is declared in module `{home}` — bind it with `use {q}::{{ {n} }}` (or qualify: `{q}::{n}`)"
                    ),
                );
                return TY_ERR;
            }
            return ty_node
                .map(|t| self.resolve_sig_ty_deep(t, env, None))
                .unwrap_or(TY_I32);
        }
        // a mounted dep's const
        if let Some((ty, _)) = self.extern_const(name) {
            return ty;
        }
        self.err(sp, format!("unknown name `{n}`"));
        TY_ERR
    }

    /// the fn VALUE's type — `fn(params) -> ret` — read off a free-fn
    /// decl. The fn-value lane's own answer minus the mint: `typeof f`
    /// reads the signature, it never binds a body.
    fn typeof_fn_value(&mut self, name: IdentId, fnode: Handle<FnNode>, sp: Span) -> TypeId {
        let fd = fnode.get(self.ast).clone();
        let n = self.name(name).to_string();
        if fd.is_async() {
            self.err(
                sp,
                format!("`{n}` is async — call it; async fns have no value in this build"),
            );
            return TY_ERR;
        }
        if !fd.generics.is_empty() {
            self.err(
                sp,
                format!(
                    "`{n}` is generic — call it (spelling the type arguments there); a bare fn path has none to give"
                ),
            );
            return TY_ERR;
        }
        let mut ptys = Vec::new();
        for p in &fd.params {
            if let Some(t) = self.param_ty(*p) {
                ptys.push(self.resolve_sig_ty_deep(t, &[], None));
            }
        }
        let ret = fd
            .ret
            .map(|r| self.resolve_sig_ty_deep(r, &[], None))
            .unwrap_or(TY_NIL);
        self.mk_fn_ty(ptys, ret)
    }

    /// a multi-segment operand: a child-mod walk (`m::CONST`,
    /// `m::T::member`) or a member pair in the current module
    /// (`T::member`, `Color::Red`).
    fn typeof_path(&mut self, segs: &[PathSeg], env: &[(IdentId, TypeId)], sp: Span) -> TypeId {
        let from = self.cur_mod.clone();
        // a child-mod head extends the walk (the qualified decl path)
        if let Some(mut m) = self.resolve_mod_head(&from, segs[0].name.ident) {
            for (i, seg) in segs.iter().enumerate().skip(1) {
                if let Some((path, _)) = self
                    .mods
                    .scopes
                    .get(&m)
                    .and_then(|s| s.children.get(self.name(seg.name.ident)))
                {
                    m = path.clone();
                    continue;
                }
                if i == segs.len() - 2 {
                    return self.typeof_member_in(&m, &segs[i], &segs[i + 1], env, sp);
                }
                if i == segs.len() - 1 {
                    return self.typeof_leaf_in(&m, seg, env, sp);
                }
                self.err(
                    sp,
                    format!(
                        "`{}` is not a module under `{}` — only `mod` children extend a qualified path",
                        self.name(seg.name.ident),
                        m
                    ),
                );
                return TY_ERR;
            }
            self.err(sp, "a module is not a value — `typeof` names a decl");
            return TY_ERR;
        }
        // a dep module of a use binding (`math::PI`): the leaf answers
        // among the module's exported consts (fns have no bare value)
        if let Some(dm) = self.extern_mod(segs[0].name.ident) {
            let mut m = dm;
            for seg in segs.iter().take(segs.len() - 1).skip(1) {
                match m.children.get(&seg.name.ident).cloned() {
                    Some(child) => m = child,
                    None => {
                        self.err(
                            sp,
                            format!(
                                "`{}` is not a module of `{}` — only `pub mod` children extend a dep module path",
                                self.name(seg.name.ident),
                                self.name(segs[0].name.ident)
                            ),
                        );
                        return TY_ERR;
                    }
                }
            }
            let name = segs[segs.len() - 1].name.ident;
            if let Some(&(ty, _)) = m.consts.get(&name) {
                return ty;
            }
            if m.fns.contains_key(&name) {
                self.err(
                    sp,
                    format!(
                        "`{}` is a fn — call it, never name it bare (a fn's type is spelled `fn(..) -> ..`)",
                        self.name(name)
                    ),
                );
                return TY_ERR;
            }
            self.err(sp, format!("unknown name `{}`", self.name(name)));
            return TY_ERR;
        }
        // `T::member` in the current module
        if segs.len() == 2 {
            return self.typeof_member_in(&from, &segs[0], &segs[1], env, sp);
        }
        self.err(
            sp,
            format!(
                "unknown name `{}`",
                segs.iter()
                    .map(|s| self.name(s.name.ident).to_string())
                    .collect::<Vec<_>>()
                    .join("::")
            ),
        );
        TY_ERR
    }

    /// the leaf of a qualified decl path in module `m`: a fn value or
    /// a const (the crossing predicate gates); a TYPE name is not a
    /// value — the value lane's diagnostic stands.
    fn typeof_leaf_in(
        &mut self,
        m: &str,
        seg: &PathSeg,
        env: &[(IdentId, TypeId)],
        sp: Span,
    ) -> TypeId {
        let from = self.cur_mod.clone();
        let name = seg.name.ident;
        let n = self.name(name).to_string();
        if let Some(fnode) = self.fn_in(m, name) {
            let vis = fnode.get(self.ast).vis();
            if !self.vis_crosses(&from, m, vis) {
                self.err(
                    sp,
                    format!("`{m}::{n}` — {}", self.vis_hint(name, &from, m, vis)),
                );
                return TY_ERR;
            }
            return self.typeof_fn_value(name, fnode, sp);
        }
        if let Some((_, ty_node, _, lvis)) = self.const_in(m, name) {
            if !self.vis_crosses(&from, m, lvis) {
                self.err(
                    sp,
                    format!("`{m}::{n}` — {}", self.vis_hint(name, &from, m, lvis)),
                );
                return TY_ERR;
            }
            return ty_node
                .map(|t| self.resolve_sig_ty_deep(t, env, None))
                .unwrap_or(TY_I32);
        }
        if self.enum_in(m, name).is_some() || self.data_in(m, name).is_some() {
            self.err(
                sp,
                format!(
                    "`{n}` is a type — a `typeof` operand names a value (`typeof {n}::new`), not a type"
                ),
            );
            return TY_ERR;
        }
        self.err(sp, format!("unknown name `{m}::{n}`"));
        TY_ERR
    }

    /// the member pair (`Color::Red`, `T::m` — also under a walked
    /// module, `m::T::m`): the enum variant namespace keeps precedence
    /// (a variant IS the enum's value), then the struct's member — the
    /// one projection the call/value lanes share, read-only here.
    fn typeof_member_in(
        &mut self,
        m: &str,
        head: &PathSeg,
        member: &PathSeg,
        env: &[(IdentId, TypeId)],
        sp: Span,
    ) -> TypeId {
        let from = self.cur_mod.clone();
        let base = head.name.ident;
        let mname = member.name.ident;
        // the head available exactly where the value lane's is
        if let Some(home) = self.type_home(base) {
            if home != self.cur_mod {
                let q = home.replace('/', "::");
                let prefix = if q.is_empty() {
                    String::new()
                } else {
                    format!("{q}::")
                };
                self.err(
                    sp,
                    format!(
                        "`{}` is declared in module `{home}` — bind it with `use {q}::{{ {} }}` (or qualify: `{}{}::{}`)",
                        self.name(base),
                        self.name(base),
                        prefix,
                        self.name(base),
                        self.name(mname),
                    ),
                );
                return TY_ERR;
            }
        }
        // the enum variant namespace first
        let enum_hit = if m == self.cur_mod {
            self.enum_here(base)
        } else {
            self.enum_in(m, base)
        };
        if let Some(e) = enum_hit {
            if !head.generics.is_empty() || !member.generics.is_empty() {
                self.err(sp, "generic paths are not supported in this build");
                return TY_ERR;
            }
            if !self.vis_crosses(&from, m, e.vis) {
                self.err(
                    sp,
                    format!(
                        "`{m}::{}` — {}",
                        self.name(base),
                        self.vis_hint(base, &from, m, e.vis)
                    ),
                );
                return TY_ERR;
            }
            if e.members.contains(&mname) {
                return e.ty;
            }
            // NOT a variant — the member lane answers below
        }
        // an interface head: members are signatures, never a value
        if self.find_iface(base).is_some() {
            self.err(
                sp,
                format!(
                    "`{}` is an interface — its members are signatures; call one on a value (`x.{}(..)`)",
                    self.name(base),
                    self.name(mname)
                ),
            );
            return TY_ERR;
        }
        // the struct's member: the head's spelled generics are the
        // instantiation, the member's own binders ride the site
        let d = if m == self.cur_mod {
            self.data_here(base)
        } else {
            self.data_in(m, base)
        };
        let Some(d) = d else {
            self.err(
                sp,
                format!("unknown name `{}::{}`", self.name(base), self.name(mname)),
            );
            return TY_ERR;
        };
        if !self.vis_crosses(&from, m, d.vis) {
            self.err(
                sp,
                format!(
                    "`{m}::{}` — {}",
                    self.name(base),
                    self.vis_hint(base, &from, m, d.vis)
                ),
            );
            return TY_ERR;
        }
        let Some((_, mnode)) = d.methods.iter().find(|(nm, _)| *nm == mname).cloned() else {
            self.err(
                member.name.span,
                format!(
                    "no member `{}` on struct `{}`",
                    self.name(mname),
                    self.name(base)
                ),
            );
            return TY_ERR;
        };
        let md = mnode.get(self.ast).clone();
        // the member dial, exactly as on a call
        if let Some(msg) = self.member_vis_err(base, mnode.span(self.ast), mname, md.vis()) {
            self.err(sp, msg);
            return TY_ERR;
        }
        if md.is_async() {
            self.err(
                sp,
                format!(
                    "`{}::{}` is async — async methods have no value in this build",
                    self.name(base),
                    self.name(mname)
                ),
            );
            return TY_ERR;
        }
        // the value grammar cannot spell member generics — a generic
        // member has no value (the call form is the one spelling)
        if !md.generics.is_empty() {
            let binders = md
                .generics
                .iter()
                .map(|g| self.name(*g).to_string())
                .collect::<Vec<_>>()
                .join(", ");
            self.err(
                member.name.span,
                format!(
                    "`{}::{}` is generic — a generic member has no value; call it with its type arguments (`{}::{}<{}>(..)`)",
                    self.name(base),
                    self.name(mname),
                    self.name(base),
                    self.name(mname),
                    binders,
                ),
            );
            return TY_ERR;
        }
        // the head's instantiation: the spelled generics (resolved
        // under the current env — generic bodies substitute), the
        // declared arity exact
        let args: Vec<TypeId> = head
            .generics
            .iter()
            .map(|&g| self.resolve_sig_ty_deep(g, env, None))
            .collect();
        let self_ty = if d.generics.is_empty() {
            d.ty
        } else {
            if args.len() != d.generics.len() {
                self.err(
                    sp,
                    format!(
                        "`{}` takes {} type arguments — found {}",
                        self.name(base),
                        d.generics.len(),
                        args.len()
                    ),
                );
                return TY_ERR;
            }
            self.mk_data_inst(base, args.clone(), sp)
        };
        // the substitution IS (param -> arg); a non-generic head
        // carries none
        let subst: Vec<(IdentId, TypeId)> = d.generics.iter().copied().zip(args).collect();
        let mut ptys = Vec::with_capacity(md.params.len());
        for p in &md.params {
            ptys.push(if self.is_self_param(*p) {
                self_ty
            } else {
                self.param_ty(*p)
                    .map(|t| self.resolve_sig_ty_deep(t, &subst, Some(self_ty)))
                    .unwrap_or(TY_I32)
            });
        }
        let ret = md
            .ret
            .map(|r| self.resolve_sig_ty_deep(r, &subst, Some(self_ty)))
            .unwrap_or(TY_NIL);
        self.mk_fn_ty(ptys, ret)
    }

    /// global trait-method slot id (assigned per trait
    /// instantiation; v1 non-generic ifaces only)
    pub fn iface_slot(&self, iface_id: u32, method: u32) -> Option<u32> {
        let mut slot = 0;
        for (i, t) in self.ifaces.iter().enumerate() {
            for m in 0..t.methods.len() {
                if i as u32 == iface_id && m as u32 == method {
                    return Some(slot);
                }
                slot += 1;
            }
        }
        None
    }

    // ---- type construction ----
    // synthesized type names intern into the Ctx's interner — structural
    // dedup keys on (name id, kind), and equal shapes always intern equal
    // name text, so the id compare in `TypeTable::intern` stays sound

    pub fn mk_array(&mut self, elem: TypeId) -> TypeId {
        let name = self.intern(&format!("Array<{}>", self.type_name(elem)));

        self.types.intern(RutType {
            name,
            kind: TyKind::Array { elem },
        })
    }
    /// `map<K, V>` — the keyed table. The map type lane owns key
    /// admission; this is the plain row mint.
    pub fn mk_map(&mut self, key: TypeId, val: TypeId) -> TypeId {
        let name = self.intern(&format!(
            "map<{}, {}>",
            self.type_name(key),
            self.type_name(val)
        ));
        self.types.intern(RutType {
            name,
            kind: TyKind::Map { key, val },
        })
    }
    /// The map's one key-admission predicate: the integer primitives,
    /// `bool`, `str`, and `bytes` have a stable equality contract; a
    /// float, record, or any other kind does not. The poison type and a
    /// template placeholder pass silently (their own lane already
    /// diagnosed / has not yet substituted).
    pub fn map_key_ok(&self, key: TypeId) -> bool {
        if self.ty_is_err(key) || self.is_template_param(key) {
            return true;
        }
        // a `#<param>` placeholder row (the template window's leaf): an
        // EMPTY record row whose name carries the non-identifier `#`.
        // A synthesized internal row with a generic body
        // (`#future_frame<..>`) carries fields, so it never passes here.
        if let Some(row) = self.types.types.get(self.types.dense(key) as usize) {
            if matches!(&row.kind, TyKind::Data { fields } if fields.is_empty())
                && self.interner.name(row.name).starts_with('#')
            {
                return true;
            }
        }
        matches!(
            key,
            TY_I8
                | TY_I16
                | TY_I32
                | TY_I64
                | TY_U8
                | TY_U16
                | TY_U32
                | TY_U64
                | TY_BOOL
                | TY_STR
                | TY_BYTES
        )
    }
    /// The key-admission diagnostic's one spelling.
    pub fn map_key_err(&self, key: TypeId) -> String {
        format!(
            "map keys are the integer primitives, `bool`, `str`, and `bytes` — `{}` has no stable equality contract; encode a custom key canonically to `bytes`.",
            self.type_name(key)
        )
    }
    /// A trait-typed value (`i: I`) — the trait object type: a cell handle whose cell's own
    /// type reaches the vtable
    pub fn mk_iface_obj(&mut self, iface_id: u32) -> TypeId {
        let tname = self
            .interner
            .name(self.ifaces[iface_id as usize].name)
            .to_string();
        let name = self.intern(&format!("[interface] {tname}"));
        self.types.intern(RutType {
            name,
            kind: TyKind::IfaceObj { iface_id },
        })
    }
    /// `?T` — a nil-able cell (the `mk_array`
    /// shape). The three crossing elems answer their BOOT rows (the
    /// legal-host-returns phase): a source-spelled `?str`/`?bytes`/
    /// `?opaque` and a `.d.rut` row's `-> ?T` are ONE type — the boot
    /// id — so a wrapper fn returning a host row's optional widens by
    /// identity, never by shape (the nominal law). The boot rows ARE
    /// `Opt { elem }` of exactly these elems, and every program's table
    /// carries them (boot_len).
    pub fn mk_opt(&mut self, elem: TypeId) -> TypeId {
        match elem {
            TY_STR => return TY_OPT_STR,
            TY_BYTES => return TY_OPT_BYTES,
            TY_OPAQUE => return TY_OPT_OPAQUE,
            _ => {}
        }
        let name = self.intern(&format!("?{}", self.type_name(elem)));
        self.types.intern(RutType {
            name,
            kind: TyKind::Opt { elem },
        })
    }
    /// `(A, B, ..)` — a record with numeric field names
    pub fn mk_tuple(&mut self, elems: Vec<TypeId>) -> TypeId {
        let name = self.intern(&format!(
            "({})",
            elems
                .iter()
                .map(|&t| self.type_name(t))
                .collect::<Vec<_>>()
                .join(", ")
        ));
        let fields = elems
            .into_iter()
            .enumerate()
            .map(|(i, ty)| FieldInfo {
                name: self.intern(&i.to_string()),
                ty,
                vis: FieldVis::Pub,
            })
            .collect();
        self.types.intern(RutType {
            name,
            kind: TyKind::Data { fields },
        })
    }
    pub fn mk_fn_ty(&mut self, params: Vec<TypeId>, ret: TypeId) -> TypeId {
        let ps: Vec<String> = params
            .iter()
            .map(|&p| self.type_name(p).to_string())
            .collect();
        let name = self.intern(&format!("fn({}) -> {}", ps.join(", "), self.type_name(ret)));
        self.types.intern(RutType {
            name,
            kind: TyKind::Fn { params, ret },
        })
    }
}

pub type NodeId2 = IdentId;

pub(crate) fn seg_str(ctx: &Ctx, segs: &[PathSeg]) -> String {
    segs.iter()
        .map(|s| ctx.name(s.name.ident).to_string())
        .collect::<Vec<_>>()
        .join("::")
}

// int suffix → type id
pub fn int_suffix_ty(s: IntSuffix) -> TypeId {
    match s {
        IntSuffix::U8 => TY_U8,
        IntSuffix::U16 => TY_U16,
        IntSuffix::U32 => TY_U32,
        IntSuffix::U64 => TY_U64,
        IntSuffix::I8 => TY_I8,
        IntSuffix::I16 => TY_I16,
        IntSuffix::I32 => TY_I32,
        IntSuffix::I64 => TY_I64,
    }
}

/// The ten numeric primitives — the only `as` cast source/target kinds
/// (`Bool` is excluded).
pub fn numeric_prim(p: PrimTy) -> bool {
    matches!(
        p,
        PrimTy::U8
            | PrimTy::U16
            | PrimTy::U32
            | PrimTy::U64
            | PrimTy::I8
            | PrimTy::I16
            | PrimTy::I32
            | PrimTy::I64
            | PrimTy::F32
            | PrimTy::F64
    )
}

pub fn float_suffix_ty(s: FloatSuffix) -> TypeId {
    match s {
        FloatSuffix::F32 => TY_F32,
        FloatSuffix::F64 => TY_F64,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rut_core::types::{RutType, TY_I32, TY_I64};

    /// Two map rows spelling the same `map<K, V>` are one type; a
    /// different value leaf is not.
    #[test]
    fn spells_same_compares_map_key_and_val() {
        let doc = rut_ast::parser::parse_with_recover(String::new(), rut_ast::parser::Mode::Impl);
        let mut ctx = Ctx::new(doc.ast());
        ctx.types.packed = false;
        let name = ctx.interner.intern("map<i32, i32>");
        let a = ctx.types.types.len() as u32;
        ctx.types.types.push(RutType {
            name,
            kind: TyKind::Map {
                key: TY_I32,
                val: TY_I32,
            },
        });
        let b = ctx.types.types.len() as u32;
        ctx.types.types.push(RutType {
            name,
            kind: TyKind::Map {
                key: TY_I32,
                val: TY_I32,
            },
        });
        let other = ctx.interner.intern("map<i32, i64>");
        let c = ctx.types.types.len() as u32;
        ctx.types.types.push(RutType {
            name: other,
            kind: TyKind::Map {
                key: TY_I32,
                val: TY_I64,
            },
        });
        // the SAME interned name with a different leaf: `type_name`
        // cannot tell these apart, so only the Map `kind_spell` arm can
        let d = ctx.types.types.len() as u32;
        ctx.types.types.push(RutType {
            name,
            kind: TyKind::Map {
                key: TY_I32,
                val: TY_I64,
            },
        });
        assert_ne!(a, b, "the rows are distinct ids");
        assert!(
            ctx.spells_same(a, b),
            "the same key/val spelling is one type"
        );
        assert!(
            !ctx.spells_same(a, c),
            "a different value leaf is not the same type"
        );
        assert!(
            !ctx.spells_same(a, d),
            "a same-named row with a different value leaf is not the same type"
        );
    }

    /// The carried spelling lane re-mints a map through the one
    /// constructor: `type_from_text("map<str, i32>")` is the same row a
    /// source annotation would mint, and `map_key_ok` names the admitted
    /// key set.
    #[test]
    fn type_from_text_round_trips_a_map() {
        let doc = rut_ast::parser::parse_with_recover(String::new(), rut_ast::parser::Mode::Impl);
        let mut ctx = Ctx::new(doc.ast());
        ctx.types.packed = false;
        let spelled = ctx
            .type_from_text("map<str, i32>")
            .expect("the carried spelling re-mints");
        match ctx.types.kind(spelled) {
            TyKind::Map { key, val } => {
                assert_eq!(*key, TY_STR);
                assert_eq!(*val, TY_I32);
            }
            other => panic!("expected a map row, got {other:?}"),
        }
        let annotated = ctx.mk_map(TY_STR, TY_I32);
        assert_eq!(spelled, annotated, "one spelling, one structural row");

        // a nested optional value round-trips too
        let nested = ctx
            .type_from_text("map<bytes, ?i32>")
            .expect("nested value spelling resolves");
        match ctx.types.kind(nested) {
            TyKind::Map { key, val } => {
                assert_eq!(*key, TY_BYTES);
                assert!(matches!(ctx.types.kind(*val), TyKind::Opt { .. }));
            }
            other => panic!("expected a map row, got {other:?}"),
        }

        assert!(ctx.map_key_ok(TY_STR));
        assert!(ctx.map_key_ok(TY_BOOL));
        assert!(ctx.map_key_ok(TY_U64));
        assert!(!ctx.map_key_ok(TY_F64));
        assert!(!ctx.map_key_ok(TY_NIL));
        assert!(ctx.map_key_ok(TY_ERR), "the poison passes silently");
    }
}
