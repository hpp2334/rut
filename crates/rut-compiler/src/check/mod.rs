//! Resolve + collect over the flat arena: module symbols,
//! the type table, ifaces & impls (the requires-graph shape lives here),
//! visibility. Body compilation (fused typecheck + codegen — see lir.rs)
//! runs over what this pass collects. Errors are Diags; a module with any
//! diag stops before emit.

use rut_ast::lexer::diag::Diag;
use rut_ast::lexer::span::Span;
use rut_ast::lexer::token::{FloatSuffix, IntSuffix};
use rut_ast::*;
use rut_ir::program::{canon, Canon, ConstVal, FuncCode, IfaceDesc, InstKey};
use rut_ir::types::*;
use rut_ir::{sym, Interner};

pub(crate) mod collect;
mod externs;
mod impls;
mod inst;
mod members;
mod resolve;

pub(crate) use impls::MemberSrc;

// ---- row aliases: the recurring ledger shapes, named once ----

/// A let-decl ledger row: `(name, declared ty, init, visibility)`.
pub type ModuleConstRow = (rut_ir::Name, Option<TyRef>, ExprRef, Vis);
/// A data-decl field row: `(name, ty, default expr, visibility)`.
pub type FieldRow = (rut_ir::Name, TypeId, Option<ExprRef>, Option<Vis>);
/// A lambda's resolved signature: `(generic params, ret, named params)`.
pub type LambdaSig = (Vec<TypeId>, TypeId, Vec<(rut_ir::Name, TypeId)>);
/// An extern enum row: the minted ty plus `(variant name, discriminant)`.
pub type ExternEnumRow = (TypeId, Vec<(rut_ir::Name, i64)>);
/// A seed impl row: `(trait text, target ty, method names, assoc-fn names)`.
pub type SeedImplRow = (String, TypeId, Vec<(String, u32)>, Vec<(String, u32)>);
/// An inherent-method lookup hit: `(fn row, param list offset, params)`.
pub type InherentRow = (usize, usize, Vec<(rut_ir::Name, TypeId)>);
/// A signature-resolution memo key: the annotation node, its
/// substitution env, the `Self` binding, and the module it resolves
/// in. An annotation that names none of the env's idents is
/// ENV-INDEPENDENT — its key carries the EMPTY env, so a read under a
/// partial substitution and a read under the completed one are ONE
/// question. See [`Ctx::resolve_sig_ty`].
pub type SigKey = (
    rut_ast::AnyHandle,
    Vec<(rut_ir::Name, TypeId)>,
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
    pub name: rut_ir::Name,
    pub ty: TypeId,
    /// member name → index
    pub members: Vec<rut_ir::Name>,
    /// the `enum` item's slot — the declaration's module is read off
    /// its span (file modules, phase 3)
    pub node: ItemRef,
    /// the declared visibility — the crossing predicate's input
    pub vis: Vis,
}

#[derive(Clone, Debug)]
pub struct DataDecl {
    pub name: rut_ir::Name,
    pub ty: TypeId,
    /// the declaration's AST slot — re-read to instantiate generics
    pub node: ItemRef,
    /// (name, ty, initializer, member vis — None = the module-private
    /// default; checked when modules load, M2) in decl order
    pub fields: Vec<FieldRow>,
    /// body methods (name → MethodDecl node)
    pub methods: Vec<(rut_ir::Name, Handle<MethodDeclNode>)>,
    pub generics: Vec<rut_ir::Name>,
    /// The type head's admission bounds
    /// (`struct Pair<K requires i8 | … | bytes, V>`); checked at every
    /// `mk_data_inst`. Empty without bounds.
    pub requires: Vec<(rut_ir::Name, TyRef)>,
    /// the head's declared interface-object rows, resolved (template rows
    /// carry `#<param>` leaves for a generic type)
    pub impls: Vec<TypeId>,
    /// the subset whose interface and required members are fully `pub`
    /// (the export-crossable rows)
    pub impls_cross: Vec<TypeId>,
    /// the head's impl list as written — resolved in pass 2, when every
    /// interface name and signature is in scope
    pub(crate) impl_nodes: Vec<TyRef>,
    /// the declared visibility — the crossing predicate's input
    pub vis: Vis,
    /// the declaration's linkage (`Plain`/`Host`/`Intrinsic`) — the
    /// hidden-slot, field-visibility and export laws read it
    pub linkage: Linkage,
}

#[derive(Clone, Debug)]
pub struct IfaceDeclInfo {
    pub name: rut_ir::Name,
    pub id: u32,
    pub node: ItemRef,
    /// generic parameters (`trait Foo<T>`) — empty for non-generic ones
    pub generics: Vec<rut_ir::Name>,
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
    pub name: rut_ir::Name,
    pub node: ItemRef,
    /// the target as written
    pub target: TyRef,
    pub resolved: Option<AliasTarget>,
    /// the declared visibility — the crossing predicate's input
    pub vis: Vis,
}

/// A generic type bound from a used module's exports: the declaring
/// package owns every instantiation of it. The consumer holds the
/// TEMPLATE (its field descriptors, with `#<param>` placeholder leaves)
/// so it can lay a concrete instantiation out — the bodies compile in
/// the owner, which the consumer's instantiation requests name.
#[derive(Clone, Debug)]
pub struct ExternGeneric {
    /// the declaring pkg's spec
    pub owner: String,
    /// the generic parameters, in declaration order
    pub params: Vec<rut_ir::Name>,
    /// the template row's id in THIS module's table (registered from the
    /// exporter's carried block; its field descriptors carry the
    /// `#<param>` placeholder leaves)
    pub template: TypeId,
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

/// One capture of a lambda: the binding's `(name, value type, is_const)`,
/// plus the capture law's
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
    pub name: rut_ir::Name,
    pub ty: TypeId,
    pub is_const: bool,
    pub cell: Option<TypeId>,
    pub origins: Vec<TypeId>,
}

#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub enum FnKey {
    Free(rut_ir::Name),
    Method {
        data: rut_ir::Name,
        name: rut_ir::Name,
    },
    /// one lambda AST node (its enclosing fn is non-generic in this build,
    /// so one instantiation per node)
    Lambda(Handle<LambdaNode>),
    /// one `async { }` block AST node (v20): the mint plan (captures +
    /// answer type) rides `ctx.async_block_sigs`; unit-local like a
    /// lambda — no ledger row
    AsyncBlock(Handle<AsyncBlockNode>),
    /// An engine-backed thunk: a bodyless FuncCode whose
    /// `host` names the embedder's registered body — the sleep
    /// future's `Future::yield`. The VM joins it like any host fn.
    HostThunk(rut_ir::Name),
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
    pub caps: Vec<(rut_ir::Name, TypeId)>,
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
    pub subst: Vec<(rut_ir::Name, TypeId)>,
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
    /// the unit's NORMALIZED text — every span in `ast` indexes it (the
    /// span×src join's right operand; a host row's name is its span's
    /// slice, never an interner read-back)
    pub text: &'a str,
    /// the session's interner — ONE table per compilation, borrowed
    /// `&mut`: the parse interned here, every dep's ids already resolve,
    /// and synthesized names intern alongside. An id compares across
    /// units; nothing reads a spelling back out of a synthesized id.
    pub names: &'a mut Interner,
    /// every name the module's `use` statements wrote — the binding
    /// gate for used exports (the prelude is used,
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
    pub funcs: Vec<FuncCode>,
    pub consts: Vec<ConstVal>,
    pub exports: Vec<(rut_ir::Name, u32)>,
    // decl tables
    pub enums: Vec<(IdentId, EnumDecl)>,
    pub datas: Vec<(IdentId, DataDecl)>,
    /// the emitted (type, interface) declaration pairs — the ONE table
    /// the vtable fill reads (`build_vtables` walks it wholesale, so a
    /// declared pair fills its row even when no site ever boxes the
    /// value as that interface)
    pub type_impls: Vec<(TypeId, u32)>,
    /// used types' crossable declared impls (consumer-side iface ids)
    pub extern_type_impls: std::collections::HashMap<TypeId, Vec<u32>>,
    /// used generic templates' declared impl rows (iface-object TypeIds)
    pub extern_generic_impls: std::collections::HashMap<IdentId, Vec<TypeId>>,
    /// the generic impl templates' parameter names, in declaration order
    /// (the same rows as `extern_generic_impls`; used when a carried
    /// instantiation's base name was never bound in this file)
    pub extern_generic_impl_params: std::collections::HashMap<IdentId, Vec<rut_ir::Name>>,
    /// the generic type's TEMPLATE row, keyed by its base name — registered
    /// for every exported generic so a factory-carried instantiation can
    /// find the inherent surface without a source spelling of the name
    pub extern_generic_templates: std::collections::HashMap<IdentId, TypeId>,
    /// the per-type memo behind [`Ctx::declared_impls`]
    decl_impls_cache: std::collections::HashMap<TypeId, Option<Vec<u32>>>,
    /// the interface bounds in scope for THIS unit's generic items
    /// (`fn f<T requires Shape>` / struct requires naming an interface):
    /// generic param ident → interface id. The mirror-body law reads
    /// these — a member call on a carried instantiation binds through
    /// the bound's descriptor.
    pub iface_bounds: std::collections::HashMap<IdentId, u32>,
    /// the carried rows' home spec (the mirror ledger's owner anchor),
    /// keyed by the row's canonical structural identity; the
    /// REQUESTER-CARRIED rows themselves are the table's seed blocks —
    /// [`Ctx::row_is_seed`] reads the block's own marker, the block
    /// index IS the attribution.
    pub carried_names: std::collections::HashMap<Canon, String>,
    /// the requester-carried declared-conformance rows: canonical type
    /// key → interface ids (mapped into THIS unit's table at the seed
    /// attach).
    /// A carried row with a visible proof may cross an interface
    /// boundary; a carried row with none is refused, never admitted into
    /// an empty fill.
    pub carried_impls: std::collections::HashMap<Canon, Vec<u32>>,
    /// the owner override for the next mirrored method inst (the
    /// carried-type law: the mirror's ledger row names the type's HOME
    /// unit, so link unifies it with the real body)
    pub pending_mirror_owner: Option<String>,
    pub module_consts: Vec<ModuleConstRow>,
    // name → index maps
    pub fn_index: Vec<rut_ir::Name>,
    /// free fn decl nodes: (name, Fn node)
    pub fn_nodes: Vec<(rut_ir::Name, Handle<FnNode>)>,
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
    /// `offer fn` names: the host-callable surface
    pub offers: Vec<rut_ir::Name>,
    /// the `offer fn` decl nodes (name, Fn node), index-aligned with
    /// [`Ctx::offers`] — the uniqueness gate cites the first offer's
    /// module from these (the name alone cannot: sibling same-name
    /// offers share one IdentId)
    pub offer_nodes: Vec<(rut_ir::Name, Handle<FnNode>)>,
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
    pub builtin_impls: std::collections::HashMap<IdentId, Vec<(TypeId, rut_ir::ops::Intrinsic)>>,
    /// used constants (native modules: `calc::PI`):
    /// `(binding file, name)` -> (type, bits) — per-file
    pub extern_consts: std::collections::HashMap<(String, IdentId), (TypeId, u64)>,
    /// used types: `(binding file, name)` -> the exporter's
    /// scope-qualified type id — per-file (the binding law)
    pub extern_types: std::collections::HashMap<(String, IdentId), TypeId>,
    /// intrinsic types bound from used modules' exports (the v36
    /// linkage flag): the literal ban and the hidden-slot law read this
    /// set (a local intrinsic decl is answered by [`DataDecl::linkage`]).
    pub intrinsic_types: std::collections::HashSet<TypeId>,
    /// used core builtin ifaces: name -> contract
    /// ifaces a used module's exports carry:
    /// name -> the descriptor registered in this module's table. The
    /// name binds only when the module used it — the use-both gate.
    pub extern_iface_decls: std::collections::HashMap<IdentId, ExternIface>,
    /// trait impls registered by used modules' exports
    /// used enums (the linkable-structs phase): `(binding file, name)`
    /// → (the enum's type id, its members as bound) — a used enum's
    /// member paths (`EncodeErrorKind.Depth`) resolve through this
    /// registry; the descriptor row itself rides the carried type
    /// block. Per-file (the binding law).
    pub extern_enums: std::collections::HashMap<(String, IdentId), ExternEnumRow>,
    /// inherent-method rows bound from used modules' exports (the
    /// linkable-structs phase): the struct-method rows a consumer's
    /// `b.append(..)` / `Logger.new(..)` resolve through
    pub extern_inherents: Vec<ExternInherent>,
    /// generic fns bound from used modules' exports:
    /// `(binding file, name)` → the placeholder signature + parameter
    /// names. The call mints the mirror instantiation and requests the
    /// body from the owner. Per-file (the binding law).
    pub extern_generic_fns: std::collections::HashMap<(String, IdentId), ExternGenericFn>,
    /// The intrinsic table's native host rows (v36): registration KEY →
    /// `(params, ret)` — `compile_host_thunk` mints the bodyless
    /// `FuncCode` with `host` naming the engine's pre-bound row.
    pub native_thunks: std::collections::HashMap<Box<str>, (Vec<TypeId>, TypeId)>,
    /// The unit's OWN host rows, keyed by the registration string
    /// (`pkg::path::name`) → the wire `(params, ret)`: recorded
    /// by the unit lay's `host::collect` walk (and idempotently by the
    /// local call lane), read by `compile_host_thunk` — a declared
    /// row's thunk is the bodyless `FuncCode` whose `host` names
    /// the registration string the embedder binds.
    pub host_row_sigs: std::collections::HashMap<Box<str>, (Vec<TypeId>, TypeId)>,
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
    pub future_elems: std::collections::HashMap<TypeId, TypeId>,
    /// core's `Future<T>` generic template, recorded from the compiled
    /// core exports whether or not this file spelled the name — the
    /// weave mints struct instances without a source `use`.
    pub future_generic: Option<ExternGeneric>,
    /// the await shell: a canonical five-field frame view keyed by the
    /// answer element. `await` unwraps the struct's `h` box and types the
    /// result with this row (the engine frame's fixed prefix; the
    /// verifier's field indexing needs the static shape).
    pub future_frames: std::collections::HashMap<TypeId, TypeId>,
    /// engine-vtable fills the minted impls contribute: (target type,
    /// trait slot, func id) — the frame's `Future::yield` row and the
    /// sleep future's engine-backed row. `build_vtables` applies them
    /// after the ordinary impl walk (the minted impls have no AST
    /// method nodes for the ordinary path to walk).
    pub extra_vtable_fills: Vec<(TypeId, u32, u32)>,
    /// whether the engine-backed sleep future machinery is already minted
    pub sleep_minted: bool,
    /// the sleep future's minted frame type (the row
    /// `ensure_sleep_future` interned) — the sealing wrapper's ABI
    /// spells it; the mint tracks the id so no lane ever re-derives
    /// the row by position (the 0-base trap this table's law deletes)
    pub sleep_frame_ty: Option<TypeId>,
    /// the engine-backed select/completer futures: composite answer (or
    /// element answer) → the minted frame type — idempotent per answer
    pub select_minted: std::collections::HashMap<(TypeId, TypeId), TypeId>,
    pub completer_minted: std::collections::HashMap<TypeId, TypeId>,
    pub select_all_minted: std::collections::HashMap<TypeId, TypeId>,
    /// frame type → the `Future<answer>` struct row the mint
    /// materialized (the registry law's record: the mint knows the
    /// pair while the rows are in hand). Keyed by the FRAME, never the
    /// answer — same-spelling composite rows (a seed-registered row vs
    /// the unit's own mint) share ONE structurally-deduped Future row,
    /// so an answer-keyed inversion over `future_elems` is
    /// order-dependent and drops rows. Recorded at every mint
    /// completion; the registry drain reads it directly.
    pub frame_fut_ty: std::collections::HashMap<TypeId, TypeId>,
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
    /// This unit's manifest declares `builtin: { reflect: true }` — the
    /// participation contract's taker half: the import right. The bind
    /// gates read it against the rows' `gated_origin` flag (the origin
    /// laid once by the declaring side), and the ambient tree composes
    /// gated rows only for a declaring unit (an undeclared unit's view
    /// tombstones the module child instead).
    pub builtin_reflect: bool,
    /// The capability keys THIS unit's own manifest declares
    /// (`Builtin::declared_keys()` — the participation contract's
    /// taker half). The declaring side reads them at the export lay:
    /// an own-export row of a module whose path names a declared key
    /// lays `gated_origin` (the origin is a ROW property, laid once
    /// by the declaring side; consumers read the flag).
    pub declared_keys: Vec<&'static str>,
    /// THIS unit is the engine-mounted core tree (the embedded
    /// constructors' marker, carried from the mount) — the core-only
    /// exemptions' identity key: a pkg merely NAMED `core`/`core_host`
    /// carries no marker and never gains the exemptions.
    pub engine_core: bool,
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
    /// (uses are per file: the binding gate for exports used from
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
    /// the file whose `use` wrote it — the dep exports' per-file law,
    /// pointed inside the package.
    pub own_uses: std::collections::HashMap<(String, IdentId), String>,
    /// the origin pkg of every bound (used) name: a used
    /// type's or trait's DECLARING pkg, recorded beside the binding —
    /// the origin map covers only spliced text, a linked dep contributes
    /// no text, so its names carry their exporter's spec here
    pub extern_origins: std::collections::HashMap<IdentId, String>,
    /// core's import-gated `pub` names, keyed by IdentId — a
    /// resolution miss that hits it names the fix: `use builtin::{ Name }`.
    /// Filled from the compiled core exports' rows.
    pub pub_core: std::collections::HashSet<IdentId>,
    /// every value-lane name the mounted dep exports carry (fns,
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
    requests_seen: std::collections::HashSet<InstKey>,
    /// instantiations the graph seeded into this unit (the owner side of
    /// a request): `(decl id, args, the method ids whose bodies ride the
    /// request)` — materialized after collect, before the compile roots
    pub seeded_insts: Vec<(IdentId, Vec<TypeId>, Vec<IdentId>)>,
    /// the graph-seeded GENERIC FN bodies: `(fn id, type arguments)`
    /// — the owner side of a consumer's mirrored fn call
    pub seeded_fns: Vec<(IdentId, Vec<TypeId>)>,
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
    pub ledger_types: Vec<rut_ir::program::InstTy>,
    pub ledger_fns: Vec<rut_ir::program::InstFn>,
    /// The template window (v22): the (parameter, `#<param>` placeholder
    /// row) pairs of the generic decl whose TEMPLATE the pass is
    /// compiling. Inside the window, a bound-member call the placeholder
    /// row cannot resolve (`T::decode(r)` / `v.encode(w)`) mints a
    /// bodyless STUB instead — the wire's `TemplateRow` records it and
    /// the link-side materialization resolves each against the concrete
    /// argument's own surface. Empty outside the pass.
    pub template_params: Vec<(rut_ir::Name, TypeId)>,
    /// The bound-member stubs minted during the template window:
    /// `(stub fid, parameter placeholder row, member name)`.
    pub member_stubs: Vec<(u32, TypeId, rut_ir::Name)>,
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
    pub name: rut_ir::Name,
    pub func: u32,
    pub params: Vec<TypeId>,
    pub ret: TypeId,
    pub is_async: bool,
    pub host: Option<String>,
    /// the row's declared TYPE parameters (`pub host fn f<T>()`): the
    /// call spelling validates their count and the argv leads with one
    /// linked type id per parameter. `params` are the VALUE signature.
    pub type_params: u32,
    /// the declaring row's v36 linkage flag — an `intrinsic` free fn is
    /// lowered at the call site from the compiler's table
    pub is_intrinsic: bool,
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
    /// the GATED TOMBSTONE: the module is a gated-origin surface
    /// (`builtin::reflect`) and this unit never declared the capability,
    /// so its member rows never composed — the child answers the
    /// module-leaf binding and the qualified-head walks with the gate
    /// message instead of a walk miss
    pub gated: bool,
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
    pub methods: Vec<rut_ir::program::ExportedMethod>,
    /// the type row's v36 linkage flag — an `intrinsic` type's members
    /// lower at the call site from the compiler's table
    pub is_intrinsic: bool,
}

/// A used module's exported GENERIC fn: the owner pkg, the parameter
/// names in order, and the `#<param>`-spelled signature the call site
/// typechecks (and infers) against.
#[derive(Clone, Debug)]
pub struct ExternGenericFn {
    pub name: rut_ir::Name,
    pub owner: String,
    pub params: Vec<rut_ir::Name>,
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
                .map(|sg| ctx.spelling(sg.name).to_string())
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
    pub fn new(ast: &'a Ast, text: &'a str, names: &'a mut Interner) -> Ctx<'a> {
        Ctx::new_scoped(ast, text, names, 1)
    }

    /// A module compiled under its own scope. Borrows the SESSION's
    /// interner — the one table the whole compilation shares (Phase 3:
    /// the parse interned here, every dep's exports already carry ids
    /// from it, so nothing bridges two tables by text). Synthesized
    /// names intern here; the emitted `Program` carries a clone (the
    /// transitional stamp the VM reads until the label law lands).
    pub fn new_scoped(
        ast: &'a Ast,
        text: &'a str,
        names: &'a mut Interner,
        scope: rut_ir::ScopeId,
    ) -> Ctx<'a> {
        Ctx {
            ast,
            text,
            names,
            used: std::collections::HashSet::new(),
            diags: Vec::new(),
            poisoned: std::collections::HashSet::new(),
            types: TypeTable::new_module(scope),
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
            offers: Vec::new(),
            offer_nodes: Vec::new(),
            extern_fns: std::collections::HashMap::new(),
            host_async: std::collections::HashMap::new(),
            builtin_impls: std::collections::HashMap::new(),
            extern_consts: std::collections::HashMap::new(),
            extern_types: std::collections::HashMap::new(),
            intrinsic_types: std::collections::HashSet::new(),
            extern_iface_decls: std::collections::HashMap::new(),
            extern_type_impls: std::collections::HashMap::new(),
            extern_generic_impls: std::collections::HashMap::new(),
            extern_generic_impl_params: std::collections::HashMap::new(),
            extern_generic_templates: std::collections::HashMap::new(),
            type_impls: Vec::new(),
            decl_impls_cache: std::collections::HashMap::new(),
            iface_bounds: std::collections::HashMap::new(),
            carried_names: std::collections::HashMap::new(),
            carried_impls: std::collections::HashMap::new(),
            pending_mirror_owner: None,
            extern_inherents: Vec::new(),
            extern_enums: std::collections::HashMap::new(),
            extern_generic_fns: std::collections::HashMap::new(),
            native_thunks: std::collections::HashMap::new(),
            host_row_sigs: std::collections::HashMap::new(),
            extern_mods: std::collections::HashMap::new(),
            inst_data: std::collections::HashMap::new(),
            type_inst: std::collections::HashMap::new(),
            iface_inst: std::collections::HashMap::new(),
            future_elems: std::collections::HashMap::new(),
            future_generic: None,
            future_frames: std::collections::HashMap::new(),
            extra_vtable_fills: Vec::new(),
            sleep_minted: false,
            sleep_frame_ty: None,
            select_minted: std::collections::HashMap::new(),
            completer_minted: std::collections::HashMap::new(),
            select_all_minted: std::collections::HashMap::new(),
            frame_fut_ty: std::collections::HashMap::new(),
            async_layout: std::collections::HashMap::new(),
            async_starts: std::collections::HashMap::new(),
            crossed_async: std::collections::HashMap::new(),
            async_block_sigs: std::collections::HashMap::new(),
            async_block_founds: std::collections::HashMap::new(),
            frame_yield_slot: std::collections::HashMap::new(),
            allow_uses: false,
            own_spec: String::new(),
            builtin_reflect: false,
            declared_keys: Vec::new(),
            engine_core: false,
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
    /// `` `Disposal` is not in scope — `use builtin::{ Disposal }` ``.
    /// `None` when `n` is not one — the caller keeps its ordinary
    /// message (retired names are ordinary identifiers: they fall to
    /// the caller's plain unknown-name diagnostic). Every core name
    /// that can MISS is gated under the ambient-vocabulary law — the
    /// one ambient core name (`opaque`) resolves as a type head, so no
    /// ambient lane reaches this door.
    pub fn not_in_core_scope(&self, n: rut_ast::Name) -> Option<String> {
        self.pub_core.contains(&n.ident).then(|| {
            let name = self.spelling(n);
            format!("`{name}` is not in scope — `use builtin::{{ {name} }}`")
        })
    }

    /// The `__builtin_*` namespace law: the compiler-internal words are
    /// spellable only inside the engine package. `Some(msg)` when the
    /// name is a `__builtin_*` spelling outside it — the caller puts it
    /// in place of its ordinary miss diagnostic (the keyword's own
    /// lowering and every name terminal check it the same way).
    pub fn builtin_spelling_err(&self, name: rut_ast::Name) -> Option<String> {
        // the exemption follows the engine-mounted core tree's
        // identity (see core_host_reflect_spelling_err) — never the
        // spec string
        if self.engine_core {
            return None;
        }
        self.spelling(name).starts_with("__builtin_").then(|| {
            "`__builtin_*` is a compiler builtin — only `builtin` may spell it".to_string()
        })
    }

    /// The keyword form (`__builtin_typeof`) has no source `Name`
    /// token in the tree; its fixed well-known id answers the same law.
    pub fn builtin_spelling_err_id(&self, n: IdentId) -> Option<String> {
        if self.engine_core {
            return None;
        }
        (n == sym::BUILTIN_TYPEOF).then(|| {
            "`__builtin_*` is a compiler builtin — only `builtin` may spell it".to_string()
        })
    }

    // ---- file-module resolution helpers (phase 3) ----

    /// The file module a declaration belongs to: its span's byte start
    /// falls in exactly one mounted file's range (flat inputs answer
    /// `""`).
    pub fn mod_of(&self, sp: Span) -> &str {
        self.mods.file_of(sp.lo)
    }

    /// The gated-origin row law, at the declaring side: an own-export
    /// row is gated-origin iff THIS unit is the engine core AND the
    /// declaring module's path names a capability key the engine's own
    /// manifest declares. The bit is provenance — which surface the
    /// row belongs to — laid once by the declaring side; consumers
    /// read the flag off the row, never off path spellings.
    pub fn gated_origin(&self, mod_path: &str) -> bool {
        self.engine_core && self.declared_keys.contains(&mod_path)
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
    pub(crate) fn resolve_mod_head(&self, from: &str, name: rut_ast::Name) -> Option<String> {
        mod_head(&self.mods, &self.own_spec, from, self.spelling(name))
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
    ) -> Result<String, (rut_ast::Name, String)> {
        let segs_txt: Vec<&str> = segs.iter().map(|s| self.spelling(s.name)).collect();
        mod_walk(&self.mods, start, &segs_txt).map_err(|(i, cur)| (segs[i].name, cur))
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
        match self.fn_nodes.iter().find(|(n, _)| n.id == name) {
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
    pub(crate) fn elsewhere_hint(&self, name: rut_ast::Name) -> Option<String> {
        let home = self.decl_home(name.ident)?;
        if home == self.cur_mod {
            return None;
        }
        let n = self.spelling(name);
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
    pub(crate) fn use_elsewhere_hint(&self, name: rut_ast::Name) -> Option<String> {
        let sites = self.use_sites.get(&name.ident)?;
        let other = sites.iter().find(|m| **m != self.cur_mod)?;
        let where_ = if other.is_empty() {
            "the root module".to_string()
        } else {
            format!("module `{other}`")
        };
        let note = match self.own_uses.get(&(other.clone(), name.ident)) {
            Some(target) => format!(" (imported there from module `{target}`)"),
            None => String::new(),
        };
        Some(format!(
            "`{}` is bound by a `use` in {}{} — write the `use` in this file",
            self.spelling(name),
            where_,
            note
        ))
    }

    /// The "not bound" hint: the name IS a mounted dep's export, but
    /// no `use` statement of this compilation names it — the exact
    /// fix is writing one. `None` when the name is nobody's export
    /// (the caller keeps its plain unknown-name diagnostic).
    pub(crate) fn unbound_hint(&self, name: rut_ast::Name) -> Option<String> {
        self.dep_exports.contains(&name.ident).then(|| {
            format!(
                "`{}` is not bound — no `use` statement names it",
                self.spelling(name)
            )
        })
    }

    /// A `pub use` row's full path in module `m` — the AST is the
    /// compiler's row source (the driver's `DeclRow` table is the
    /// graph's copy of the same rows). `None` = `m` has no re-export
    /// row for `name`.
    fn reexport_row(&self, m: &str, name: IdentId) -> Option<Vec<String>> {
        for it in self.ast.root().items(self.ast) {
            let ItemRef::Use(h) = it else { continue };
            let d = h.get(self.ast);
            if d.vis() == Vis::Self_ || self.mod_of(it.span(self.ast)) != m {
                continue;
            }
            let Some(leaf) = d.names.iter().find(|n| n.ident == name) else {
                continue;
            };
            let mut path: Vec<String> = d
                .path
                .iter()
                .map(|n| self.spelling(*n).to_string())
                .collect();
            path.push(self.spelling(*leaf).to_string());
            return Some(path);
        }
        None
    }

    /// The DECLARING module when `m` re-exports `name` — law 5's one
    /// walk, the rows read off the AST. `None` = `m` has no row for the
    /// name (it is the module's own business) or the edge cycles /
    /// leaves the package.
    fn reexport_declaring(&self, m: &str, name: IdentId) -> Option<String> {
        let path = self.reexport_row(m, name)?;
        let n = path.last()?.clone();
        match reexport_edge(
            &self.mods,
            &self.own_spec,
            |mm, _n| self.reexport_row(mm, name),
            m,
            &n,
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
                .find(|a| a.name.id == name && self.mod_of(a.node.span(self.ast)) == m)
                .cloned()
        };
        find(m).or_else(|| find(&self.reexport_declaring(m, name)?))
    }

    /// A free fn declared in module `m`.
    pub(crate) fn fn_in(&self, m: &str, name: IdentId) -> Option<Handle<FnNode>> {
        let find = |m: &str| {
            self.fn_nodes
                .iter()
                .find(|(n, node)| n.id == name && self.mod_of(node.span(self.ast)) == m)
                .map(|(_, node)| *node)
        };
        find(m).or_else(|| find(&self.reexport_declaring(m, name)?))
    }

    /// A module `let` declared in module `m`.
    pub(crate) fn const_in(&self, m: &str, name: IdentId) -> Option<ModuleConstRow> {
        let find = |m: &str| {
            self.module_consts
                .iter()
                .find(|(n, _, init, _)| n.id == name && self.mod_of(init.span(self.ast)) == m)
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
        if let Some(a) = self.aliases.iter().find(|a| a.name.id == name) {
            return Some(self.mod_of(a.node.span(self.ast)).to_string());
        }
        if let Some((_, node)) = self.fn_nodes.iter().find(|(n, _)| n.id == name) {
            return Some(self.mod_of(node.span(self.ast)).to_string());
        }
        if let Some((_, _, init, _)) = self.module_consts.iter().find(|(n, ..)| n.id == name) {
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
        if let Some(a) = self.aliases.iter().find(|a| a.name.id == name) {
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
                .any(|a| a.name.id == name && self.mod_of(a.node.span(self.ast)) != here)
    }

    /// The conservative cross-module type-duplicate message (the
    /// retired program-wide law's surviving half — see
    /// [`Ctx::type_declared_elsewhere`]); the caller fires it only for
    /// a decl in another module, so the home is always present.
    pub(crate) fn dup_type_msg(&self, name: IdentId) -> String {
        let label = self
            .datas
            .iter()
            .find(|(n, _)| *n == name)
            .map(|(_, d)| d.name.text.clone())
            .or_else(|| {
                self.enums
                    .iter()
                    .find(|(n, _)| *n == name)
                    .map(|(_, d)| d.name.text.clone())
            })
            .or_else(|| {
                self.iface_decls
                    .iter()
                    .find(|(n, _)| *n == name)
                    .map(|(_, d)| d.name.text.clone())
            })
            .or_else(|| {
                self.aliases
                    .iter()
                    .find(|a| a.name.id == name)
                    .map(|a| a.name.text.clone())
            })
            .unwrap_or_default();
        match self.type_home(name) {
            Some(home) => format!(
                "duplicate type name `{label}` — already declared in module `{home}` ({})",
                self.mods.display(&home)
            ),
            None => format!("duplicate type name `{label}`"),
        }
    }

    /// The visibility-fix hint for a decl in `def_mod` with `vis`,
    /// seen from `from`. The loud half of the crossing gate: each tier
    /// names what would widen it.
    pub(crate) fn vis_hint(&self, n: &str, from: &str, def_mod: &str, vis: Vis) -> String {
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
        owner: &str,
        decl_sp: Span,
        name: &str,
        mvis: Option<Vis>,
    ) -> Option<String> {
        let def_mod = self.mod_of(decl_sp);
        let vis = mvis.unwrap_or(Vis::Self_);
        let from = self.cur_mod.clone();
        if self.vis_crosses(&from, def_mod, vis) {
            return None;
        }
        Some(format!(
            "`{owner}.{name}` — {}",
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
    ///   rows: the exports carry each field's dial ([`FieldVis`],
    ///   stamped at the exporter's collection, copied by every mirror
    ///   rebuild, riding the wire). `Pub` passes and every other dial
    ///   refuses cross-package (the strict check, never the module
    ///   predicate: `pub(pkg)` names one package, and this is not it).
    ///
    /// `None` = visible; `Some` spells the crossing fix — the phase-1
    /// wording family, the owner (the struct) prefixed.
    pub(crate) fn field_vis_err(&self, ty: TypeId, name: IdentId, label: &str) -> Option<String> {
        let dname = self
            .inst_data
            .get(&ty)
            .map(|(d, _)| *d)
            .or_else(|| self.datas.iter().find(|(_, d)| d.ty == ty).map(|(n, _)| *n));
        if let Some(dname) = dname {
            if let Some(d) = self.find_data(dname).cloned() {
                let members: Vec<FieldRef> = match d.node {
                    ItemRef::Struct(h) => h.get(self.ast).fields.clone(),
                    _ => Vec::new(),
                };
                let fvis = members
                    .iter()
                    .find_map(|&f| {
                        let FieldRef::Field(fh) = f else {
                            return None;
                        };
                        let fd = fh.get(self.ast);
                        (fd.name.ident == name).then_some(fd.vis())
                    })
                    .flatten();
                let owner = d.name.text.as_ref();
                return self.member_vis_err(owner, d.node.span(self.ast), label, fvis);
            }
            // `inst_data` names a FOREIGN decl (a mirror instantiation):
            // no body in this unit — the carried dial answers below
        }
        self.carried_field_vis_err(ty, name, label)
    }

    /// THE CONST FIELD LAW's write gate — `None` = writable. One source:
    /// the field row (stamped from the declaring AST at collection,
    /// carried on the wire for foreign rows). Constness is absolute,
    /// never module-relative: no AST half, no origin ledger.
    pub(crate) fn field_write_err(&self, ty: TypeId, name: IdentId) -> Option<String> {
        let TyKind::Struct { fields } = self.types.kind(ty) else {
            return None;
        };
        let f = fields.iter().find(|f| f.name.id == name)?;
        f.is_const.then(|| {
            format!(
                "cannot reassign `{}.{}` — a `const` field is not reassignable",
                self.type_name(ty),
                f.name.text
            )
        })
    }

    /// The field gate's carried half: `ty`'s row answers from the
    /// descriptor its exports carry (see [`Ctx::field_vis_err`]). A field
    /// this unit never declared takes the declaring package from the
    /// binding ledger (`extern_origins`, the mirror's `owner_of_data`
    /// fallback). `None` = visible.
    fn carried_field_vis_err(&self, ty: TypeId, name: IdentId, label: &str) -> Option<String> {
        let TyKind::Struct { fields } = self.types.kind(ty) else {
            return None;
        };
        let fvis = fields.iter().find(|f| f.name.id == name)?.vis;
        if fvis == FieldVis::Pub {
            return None;
        }
        let dname = self
            .inst_data
            .get(&ty)
            .map(|(d, _)| *d)
            .unwrap_or_else(|| self.types.type_at(ty).name.id);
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
        let owner = self
            .find_data(dname)
            .map(|d| d.name.text.to_string())
            .or_else(|| self.types.try_type_at(ty).map(|r| r.name.text.to_string()))
            .unwrap_or_default();
        Some(format!(
            "`{owner}.{label}` — {}",
            self.carried_vis_hint(label, origin, fvis)
        ))
    }

    /// The crossing-fix hint for a CARRIED field's dial: each tier
    /// names the dial, the package that holds it, and the one widening
    /// that crosses — `pub` (the [`Ctx::vis_hint`] conventions, the
    /// package speaking where a module would).
    fn carried_vis_hint(&self, n: &str, origin: &str, vis: FieldVis) -> String {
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

    /// Use another module's type blocks so `(scope, local)` ids
    /// resolve for typechecking and layout. The rows mount with their
    /// ids — one session interner interned every unit, so the same
    /// spelling IS the same id on both sides and nothing re-interns.
    /// `tmap` maps the exporter's interface-table indices to THIS module's
    /// interface ids: interface-typed descriptors (`[interface] Shape`) carried
    /// across must name the interface here.
    pub fn use_types(
        &mut self,
        type_blocks: Vec<(rut_ir::ScopeId, Vec<RutType>)>,
        tmap: &std::collections::HashMap<u32, u32>,
    ) {
        let blocks = type_blocks
            .into_iter()
            .map(|(scope, rows)| {
                let rows = rows
                    .into_iter()
                    .map(|mut d| {
                        if let TyKind::IfaceObj { iface_id, .. } = &mut d.kind {
                            if let Some(&g) = tmap.get(iface_id) {
                                *iface_id = g;
                            }
                        }
                        d
                    })
                    .collect();
                (scope, rows)
            })
            .collect();
        self.types.use_block(blocks);
    }

    /// [`Self::use_staged_seed_rows`] for rows already in this unit's
    /// id space (the session's one table mounts them verbatim):
    /// mount + register, no re-mapping pass.
    pub fn use_staged_seed_rows(&mut self, blocks: Vec<(rut_ir::ScopeId, Vec<RutType>)>) {
        self.types.use_seed_rows(blocks);
    }

    /// True when `t`'s row sits in a seed block — the requester-staged
    /// rows this unit carries as bare data (an owner-anchored mirror
    /// body sees the consumer's types, never its impls, and a carried
    /// `#<param>` spelling is never this unit's placeholder). The
    /// block's own `seed` marker is the one truth; there is no range
    /// bookkeeping beside it.
    pub fn row_is_seed(&self, t: TypeId) -> bool {
        self.types
            .blocks
            .get(t.scope_id() as usize)
            .and_then(|b| b.as_ref())
            .is_some_and(|b| b.seed)
    }

    pub fn err(&mut self, span: Span, msg: impl Into<String>) {
        self.diags.push(Diag::new(span, msg));
    }

    /// The poisoned-binding check: `true` when `name` names a binding
    /// whose `let` statement failed. The use site fails SILENTLY — the
    /// real cause is already on the diag list, and a second diagnostic
    /// ("unknown name") would read as a false error for a name the
    /// programmer plainly declared.
    pub fn poisoned(&self, name: rut_ir::IdentId) -> bool {
        self.poisoned.contains(&name)
    }

    /// The crossing rule: what an `offer fn` signature may
    /// carry. Primitives, `str`, `nil`, `bytes` (the binary buffer),
    /// `?T` over crossable, anonymous tuples of crossable types — and
    /// `Opaque`, the host-held box: the ONE cell shape an embedder may
    /// keep and pass back. Every other cell (`TodoList`, `Vec<Todo>`,
    /// a trait object, `Vec<u8>` itself, …) stays inside the VM.
    pub fn crosses_boundary(&self, ty: TypeId) -> bool {
        self.types.crosses_boundary(ty)
    }

    /// Compile-time enforcement of the crossing rule on every `offer fn`
    ///: a bad surface is a source diagnostic with span and
    /// parameter name — never a runtime "cannot call" surprise.
    pub fn check_offers(&mut self) {
        // THE OFFER GATE (conservative on NAME, not count): the host
        // calls offer fns BY NAME, so one program may spell many
        // differently-named offers (the digest examples' dispatcher
        // surface) — but a NAME spelled by two sibling modules'
        // offers is ambiguous. Every second spelling of an offer
        // NAME errors at its own span, citing the first's module.
        // While the compile-key boundary holds, this gate is
        // REDUNDANT with the conservative cross-module fn gate
        // (collect's pass-2 fn arm): two sibling `offer fn main`s
        // already produce that gate's "duplicate fn `main`" beside
        // this one's "duplicate `offer fn` `main`". It becomes the
        // sole refusal for the shape exactly when that boundary
        // opens (the fn keys carry their module).
        let mut seen: std::collections::HashMap<IdentId, (String, Span)> =
            std::collections::HashMap::new();
        let offers: Vec<(rut_ir::Name, Handle<FnNode>)> = self.offer_nodes.clone();
        for (name, node) in offers {
            let sp = node.span(self.ast);
            let home = self.mod_of(sp).to_string();
            match seen.get(&name.id).cloned() {
                Some((first_mod, _)) => self.err(
                    sp,
                    format!(
                        "duplicate `offer fn` `{}` — the offer fn in module `{}` ({}) already spells it; the host calls offer fns by name",
                        name.text,
                        first_mod,
                        self.mods.display(&first_mod),
                    ),
                ),
                None => {
                    seen.insert(name.id, (home, sp));
                }
            }
        }
        let offers = self.offers.clone();
        for name in offers {
            let Some((_, node)) = self.fn_nodes.iter().find(|(n, _)| n.id == name.id).cloned()
            else {
                continue;
            };
            // the offer's signature resolves in its own module
            self.cur_mod = self.mod_of(node.span(self.ast)).to_string();
            let fd = node.get(self.ast).clone();
            let fname = name.text.to_string();
            if !fd.generics.is_empty() {
                self.err(
                    node.span(self.ast),
                    format!(
                        "`offer fn {fname}` cannot be generic — the offered signature is one concrete shape"
                    ),
                );
                // the refusal poisons what it refuses: the body's
                // generics can never bind at root time (subst is empty),
                // so compiling it as a root is noise by construction —
                // the name leaves the offer list and rides nothing
                // downstream. The SIGNATURE refusals below do NOT
                // poison: a bad param/ret type leaves the body
                // compilable and its true diags landing (phase 3's law,
                // pinned in diag_once.rs).
                self.offers.retain(|n| n.id != name.id);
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
                            "`offer fn {fname}`: parameter `{}` is `{}` — only primitives, `str`, `nil`, `bytes`, `?T` over those, anonymous tuples of crossable types, and `opaque` cross the host boundary",
                            self.spelling(pd.get(self.ast).name),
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
                            "`offer fn {fname}` returns `{}` — only primitives, `str`, `nil`, `bytes`, `?T` over those, anonymous tuples of crossable types, and `opaque` cross the host boundary",
                            self.type_name(ty)
                        ),
                    );
                }
            }
        }
    }

    /// The source door: an AST name's own spelling, sliced from the
    /// unit's NORMALIZED text (`name.span` indexes `text` — the span×src
    /// join). This is where a row's label comes from when the source
    /// `rut_ast::Name` is in hand.
    pub fn spelling(&self, n: rut_ast::Name) -> &str {
        self.text(n.span)
    }

    /// A span's text — the unit's NORMALIZED text sliced at the span.
    pub fn text(&self, span: rut_ast::lexer::span::Span) -> &str {
        span.text(self.text)
    }

    /// A source name paired with its spelling as an IR row label.
    pub fn ir_name(&self, n: rut_ast::Name) -> rut_ir::Name {
        rut_ir::Name::new(n.ident, self.spelling(n))
    }

    /// Mint a synthesized name: intern the spelling AND spell the
    /// row label from the text the mint site already built — never read
    /// back out of the id.
    pub fn mint(&mut self, s: &str) -> rut_ir::Name {
        let id = self.intern(s);
        rut_ir::Name::new(id, s)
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

    /// A type's display name — the row's own label (the span×src join
    /// is the unit's; synthesized rows carry their rendered text).
    pub fn type_name(&self, id: TypeId) -> &str {
        &self.types.type_at(id).name.text
    }

    /// The first non-seed `Param` row for parameter `p` — the
    /// placeholder row the template env keys on.
    pub(crate) fn find_param_row(&self, p: IdentId) -> Option<TypeId> {
        for (s, block) in self.types.blocks.iter().enumerate() {
            let Some(b) = block else { continue };
            if b.seed {
                continue;
            }
            for (l, row) in b.rows.iter().enumerate() {
                if matches!(&row.kind, TyKind::Param { name } if name.id == p) {
                    return Some(TypeId::pack(s as rut_ir::ScopeId, l as u32));
                }
            }
        }
        None
    }

    /// Build the placeholder environment keyed by the `Param` row's
    /// `TypeId`: parameter ident → its placeholder row → the concrete
    /// argument. Missing placeholder rows mint through
    /// [`Ctx::param_placeholder`].
    pub(crate) fn placeholder_env(
        &mut self,
        params: &[rut_ir::Name],
        args: &[TypeId],
    ) -> std::collections::HashMap<TypeId, TypeId> {
        params
            .iter()
            .cloned()
            .zip(args.iter().copied())
            .map(|(p, a)| (self.param_placeholder(p), a))
            .collect()
    }

    /// [`Self::placeholder_env`] from a substitution row (the LIR's
    /// `Inst::subst` shape).
    pub(crate) fn subst_env(
        &mut self,
        subst: &[(rut_ir::Name, TypeId)],
    ) -> std::collections::HashMap<TypeId, TypeId> {
        subst
            .iter()
            .cloned()
            .map(|(p, a)| (self.param_placeholder(p), a))
            .collect()
    }

    /// Look up a parameter ident in a `Param`-row-keyed environment
    /// (matches the key by the row's `TyKind::Param` name id).
    pub(crate) fn env_arg(
        &self,
        env: &std::collections::HashMap<TypeId, TypeId>,
        p: IdentId,
    ) -> Option<TypeId> {
        env.iter().find_map(
            |(&k, &v)| match self.types.try_type_at(k).map(|r| &r.kind) {
                Some(TyKind::Param { name }) if name.id == p => Some(v),
                _ => None,
            },
        )
    }

    /// Substitute a type id that may be a `Param` row against `env`
    /// (exact row id first, then a same-parameter fallback across
    /// duplicate placeholder rows).
    pub(crate) fn subst_env_get(
        &self,
        env: &std::collections::HashMap<TypeId, TypeId>,
        t: TypeId,
    ) -> Option<TypeId> {
        if let Some(&v) = env.get(&t) {
            return Some(v);
        }
        let row = self.types.try_type_at(t)?;
        let TyKind::Param { name } = &row.kind else {
            return None;
        };
        env.iter().find_map(
            |(&k, &v)| match self.types.try_type_at(k).map(|r| &r.kind) {
                Some(TyKind::Param { name: kn }) if kn.id == name.id => Some(v),
                _ => None,
            },
        )
    }

    /// The interface descriptor's base trait id.
    pub fn iface_base(&self, iface_id: u32) -> IdentId {
        self.iface_by_id(iface_id).base
    }

    /// The interface's base display spelling (diagnostics).
    pub fn iface_display(&self, iface_id: u32) -> String {
        let base = self.iface_base(iface_id);
        self.iface_base_label(base).unwrap_or_else(|| {
            self.ifaces
                .get(iface_id as usize)
                .map(|f| f.name.text.to_string())
                .unwrap_or_default()
        })
    }

    /// The base spelling of a trait row, from its declared or carried
    /// label (never a reverse interner read).
    pub(crate) fn iface_base_label(&self, base: IdentId) -> Option<String> {
        if let Some((_, info)) = self.iface_decls.iter().find(|(n, _)| *n == base) {
            return Some(info.name.text.to_string());
        }
        self.ifaces
            .iter()
            .find(|f| f.base == base && f.args.is_empty())
            .map(|f| f.name.text.to_string())
    }

    /// Is `t` an anonymous tuple row (the `sym::TUPLE` family)?
    pub fn is_tuple_ty(&self, t: TypeId) -> bool {
        matches!(self.types.try_type_at(t), Some(r)
            if r.name.id == sym::TUPLE && matches!(r.kind, TyKind::Struct { .. }))
    }

    /// Intern a synthesized name (type instantiations, trait shapes).
    /// Source identifiers are interned by the parser — never call this
    /// for them.
    pub fn intern(&mut self, s: &str) -> IdentId {
        self.names.intern(s)
    }

    /// look a name up in the interner
    pub fn lookup_name(&self, s: &str) -> Option<IdentId> {
        self.names.lookup(s)
    }

    /// A free fn's label: the declared row, or the imported row that
    /// bound the name (the compiler's own labels, never a reverse read).
    pub(crate) fn fn_label(&self, id: IdentId) -> Option<rut_ir::Name> {
        self.fn_nodes
            .iter()
            .find(|(n, _)| n.id == id)
            .map(|(n, _)| n.clone())
            .or_else(|| {
                self.extern_generic_fns
                    .values()
                    .find(|g| g.name.id == id)
                    .map(|g| g.name.clone())
            })
            .or_else(|| {
                self.extern_fns
                    .values()
                    .find(|f| f.name.id == id)
                    .map(|f| f.name.clone())
            })
    }

    /// A declared type's label (the base spelling): the struct/enum
    /// table, the generic template row, or any mounted row naming it.
    pub(crate) fn type_label(&self, id: IdentId) -> Option<rut_ir::Name> {
        self.datas
            .iter()
            .find(|(n, _)| *n == id)
            .map(|(_, d)| d.name.clone())
            .or_else(|| {
                self.enums
                    .iter()
                    .find(|(n, _)| *n == id)
                    .map(|(_, d)| d.name.clone())
            })
            .or_else(|| {
                self.extern_generics
                    .get(&id)
                    .map(|g| self.types.type_at(g.template).name.clone())
            })
            .or_else(|| {
                self.types.blocks.iter().flatten().find_map(|b| {
                    b.rows
                        .iter()
                        .find(|r| r.name.id == id)
                        .map(|r| r.name.clone())
                })
            })
    }

    /// A method's label on its data type: the declared body member, or
    /// a carried inherent/interface row.
    pub(crate) fn method_label(&self, data: IdentId, name: IdentId) -> Option<rut_ir::Name> {
        self.find_data(data)
            .and_then(|d| {
                d.methods
                    .iter()
                    .find(|(n, _)| n.id == name)
                    .map(|(n, _)| n.clone())
            })
            .or_else(|| {
                self.extern_inherents.iter().find_map(|ih| {
                    ih.methods
                        .iter()
                        .find(|m| m.name.id == name)
                        .map(|m| m.name.clone())
                })
            })
            .or_else(|| {
                self.ifaces.iter().find_map(|f| {
                    f.methods
                        .iter()
                        .find(|m| m.name.id == name)
                        .map(|m| m.name.clone())
                })
            })
    }

    /// A free fn's display text (its row label).
    pub(crate) fn fn_text(&self, id: IdentId) -> String {
        self.fn_label(id)
            .map(|n| n.text.to_string())
            .unwrap_or_default()
    }

    /// A declared type's display text (its row label).
    pub(crate) fn type_text(&self, id: IdentId) -> String {
        self.type_label(id)
            .map(|n| n.text.to_string())
            .unwrap_or_default()
    }

    /// A method's display text (its member row label).
    pub(crate) fn method_text(&self, data: IdentId, name: IdentId) -> String {
        self.method_label(data, name)
            .map(|n| n.text.to_string())
            .unwrap_or_default()
    }

    /// Any declared row's label by id, in table order: fn, type, host
    /// thunk, interface, alias, module const, or a method anywhere.
    pub(crate) fn any_label(&self, id: IdentId) -> rut_ir::Name {
        if let Some(n) = self.fn_label(id) {
            return n;
        }
        if let Some(n) = self.type_label(id) {
            return n;
        }
        if let Some((_, info)) = self.iface_decls.iter().find(|(n, _)| *n == id) {
            return info.name.clone();
        }
        if let Some(a) = self.aliases.iter().find(|a| a.name.id == id) {
            return a.name.clone();
        }
        if let Some((n, _, _, _)) = self.module_consts.iter().find(|(n, _, _, _)| n.id == id) {
            return n.clone();
        }
        if let Some(f) = self.ifaces.iter().find(|f| f.base == id || f.name.id == id) {
            return f.name.clone();
        }
        if let Some((_, d)) = self
            .datas
            .iter()
            .find(|(_, d)| d.methods.iter().any(|(m, _)| m.id == id))
        {
            if let Some((m, _)) = d.methods.iter().find(|(m, _)| m.id == id) {
                return m.clone();
            }
        }
        rut_ir::Name::new(id, "")
    }

    /// [`Self::any_label`]'s text.
    pub(crate) fn any_text(&self, id: IdentId) -> String {
        self.any_label(id).text.to_string()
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

    /// Is this type a generic parameter's placeholder row?
    pub fn ty_is_placeholder(&self, t: TypeId) -> bool {
        let Some(row) = self.types.try_type_at(t) else {
            return false;
        };
        matches!(&row.kind, TyKind::Param { .. })
    }

    /// Do `a` and `b` spell the SAME type structurally? Identity by id,
    /// else by the row's `(name.id, inst, kind)` — recursive through
    /// every nested type leaf, bounded on recursive records.
    pub fn spells_same(&self, a: TypeId, b: TypeId) -> bool {
        self.spells_same_depth(a, b, 32)
    }

    fn spells_same_depth(&self, a: TypeId, b: TypeId, depth: u32) -> bool {
        if a == b {
            return true;
        }
        if depth == 0 || a == HOST_BOX_TID || b == HOST_BOX_TID {
            return false;
        }
        let (Some(ra), Some(rb)) = (self.types.try_type_at(a), self.types.try_type_at(b)) else {
            return false;
        };
        if ra.name.id != rb.name.id {
            return false;
        }
        match (&ra.inst, &rb.inst) {
            (None, None) => {}
            (Some(x), Some(y)) => {
                if x.args.len() != y.args.len()
                    || (ra.name.id != sym::FUTURE
                        && !self.spells_same_depth(x.base, y.base, depth - 1))
                    || !x
                        .args
                        .iter()
                        .zip(y.args.iter())
                        .all(|(&p, &q)| self.spells_same_depth(p, q, depth - 1))
                {
                    return false;
                }
            }
            _ => return false,
        }
        match (&ra.kind, &rb.kind) {
            (TyKind::Nil, TyKind::Nil)
            | (TyKind::Str, TyKind::Str)
            | (TyKind::Bytes, TyKind::Bytes)
            | (TyKind::Opaque, TyKind::Opaque)
            | (TyKind::Err, TyKind::Err) => true,
            (TyKind::Prim(x), TyKind::Prim(y)) => x == y,
            (TyKind::Array { elem: x }, TyKind::Array { elem: y })
            | (TyKind::Opt { elem: x }, TyKind::Opt { elem: y }) => {
                self.spells_same_depth(*x, *y, depth - 1)
            }
            (TyKind::Map { key: kx, val: vx }, TyKind::Map { key: ky, val: vy }) => {
                self.spells_same_depth(*kx, *ky, depth - 1)
                    && self.spells_same_depth(*vx, *vy, depth - 1)
            }
            (
                TyKind::Fn {
                    params: px,
                    ret: rx,
                },
                TyKind::Fn {
                    params: py,
                    ret: ry,
                },
            ) => {
                px.len() == py.len()
                    && px
                        .iter()
                        .zip(py.iter())
                        .all(|(&p, &q)| self.spells_same_depth(p, q, depth - 1))
                    && self.spells_same_depth(*rx, *ry, depth - 1)
            }
            (TyKind::Enum { members: mx }, TyKind::Enum { members: my }) => {
                mx.len() == my.len()
                    && mx
                        .iter()
                        .zip(my.iter())
                        .all(|((n, v), (m, w))| n.id == m.id && v == w)
            }
            (TyKind::Struct { fields: fx }, TyKind::Struct { fields: fy }) => {
                fx.len() == fy.len()
                    && fx.iter().zip(fy.iter()).all(|(x, y)| {
                        x.name.id == y.name.id && self.spells_same_depth(x.ty, y.ty, depth - 1)
                    })
            }
            (
                TyKind::AsyncFrame {
                    fields: fx,
                    host: hx,
                },
                TyKind::AsyncFrame {
                    fields: fy,
                    host: hy,
                },
            ) => {
                hx == hy
                    && fx.len() == fy.len()
                    && fx.iter().zip(fy.iter()).all(|(x, y)| {
                        x.name.id == y.name.id && self.spells_same_depth(x.ty, y.ty, depth - 1)
                    })
            }
            (
                TyKind::IfaceObj {
                    base: bx, args: ax, ..
                },
                TyKind::IfaceObj {
                    base: by, args: ay, ..
                },
            ) => {
                bx == by
                    && ax.len() == ay.len()
                    && ax
                        .iter()
                        .zip(ay.iter())
                        .all(|(&p, &q)| self.spells_same_depth(p, q, depth - 1))
            }
            (TyKind::Param { name: nx }, TyKind::Param { name: ny }) => nx.id == ny.id,
            _ => false,
        }
    }

    /// A name-only carried row's match against another row: the row's
    /// structural head `(name.id, inst)` agrees and one side carries no
    /// field list.
    pub(crate) fn name_only_same(&self, a: TypeId, b: TypeId) -> bool {
        let (Some(ra), Some(rb)) = (self.types.try_type_at(a), self.types.try_type_at(b)) else {
            return false;
        };
        let name_only = |r: &RutType| {
            matches!(&r.kind, TyKind::Struct { fields } if fields.is_empty())
                || matches!(&r.kind, TyKind::Param { .. })
        };
        if !(name_only(ra) || name_only(rb)) || ra.name.id != rb.name.id {
            return false;
        }
        if ra.name.id == sym::TUPLE {
            return false;
        }
        match (&ra.inst, &rb.inst) {
            (None, None) => true,
            (Some(x), Some(y)) => {
                (ra.name.id == sym::FUTURE || self.spells_same(x.base, y.base))
                    && x.args.len() == y.args.len()
                    && x.args
                        .iter()
                        .zip(y.args.iter())
                        .all(|(&p, &q)| self.spells_same(p, q) || self.same_instantiation(p, q))
            }
            _ => false,
        }
    }

    /// Does `t` mention one of `params` as a `Param` row anywhere in its
    /// structure (the hint lane's gate)?
    pub(crate) fn type_mentions_param(&self, t: TypeId, params: &[rut_ir::Name]) -> bool {
        self.type_mentions_param_depth(t, params, 32)
    }

    fn type_mentions_param_depth(&self, t: TypeId, params: &[rut_ir::Name], depth: u32) -> bool {
        if depth == 0 {
            return false;
        }
        let Some(row) = self.types.try_type_at(t) else {
            return false;
        };
        if let Some(inst) = &row.inst {
            if inst
                .args
                .iter()
                .any(|&a| self.type_mentions_param_depth(a, params, depth - 1))
            {
                return true;
            }
        }
        match &row.kind {
            TyKind::Param { name } => params.iter().any(|p| p.id == name.id),
            TyKind::Array { elem } | TyKind::Opt { elem } => {
                self.type_mentions_param_depth(*elem, params, depth - 1)
            }
            TyKind::Map { key, val } => {
                self.type_mentions_param_depth(*key, params, depth - 1)
                    || self.type_mentions_param_depth(*val, params, depth - 1)
            }
            TyKind::Fn { params: pp, ret } => {
                pp.iter()
                    .any(|&p| self.type_mentions_param_depth(p, params, depth - 1))
                    || self.type_mentions_param_depth(*ret, params, depth - 1)
            }
            TyKind::Struct { fields } | TyKind::AsyncFrame { fields, .. } => fields
                .iter()
                .any(|f| self.type_mentions_param_depth(f.ty, params, depth - 1)),
            TyKind::IfaceObj { args, .. } => args
                .iter()
                .any(|&a| self.type_mentions_param_depth(a, params, depth - 1)),
            _ => false,
        }
    }

    /// Does `t` mention any `Param` row (any placeholder) in its
    /// structure?
    pub(crate) fn type_has_placeholder(&self, t: TypeId) -> bool {
        self.type_has_placeholder_depth(t, 32)
    }

    fn type_has_placeholder_depth(&self, t: TypeId, depth: u32) -> bool {
        if depth == 0 {
            return false;
        }
        let Some(row) = self.types.try_type_at(t) else {
            return false;
        };
        if let Some(inst) = &row.inst {
            if inst
                .args
                .iter()
                .any(|&a| self.type_has_placeholder_depth(a, depth - 1))
            {
                return true;
            }
        }
        match &row.kind {
            TyKind::Param { .. } => true,
            TyKind::Array { elem } | TyKind::Opt { elem } => {
                self.type_has_placeholder_depth(*elem, depth - 1)
            }
            TyKind::Map { key, val } => {
                self.type_has_placeholder_depth(*key, depth - 1)
                    || self.type_has_placeholder_depth(*val, depth - 1)
            }
            TyKind::Fn { params: pp, ret } => {
                pp.iter()
                    .any(|&p| self.type_has_placeholder_depth(p, depth - 1))
                    || self.type_has_placeholder_depth(*ret, depth - 1)
            }
            TyKind::Struct { fields } | TyKind::AsyncFrame { fields, .. } => fields
                .iter()
                .any(|f| self.type_has_placeholder_depth(f.ty, depth - 1)),
            TyKind::IfaceObj { args, .. } => args
                .iter()
                .any(|&a| self.type_has_placeholder_depth(a, depth - 1)),
            _ => false,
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
    /// stub against the concrete argument's own inherent surface. The
    /// stub's signature IS the bound member's — receiver included (the
    /// one-signature law).
    pub fn mint_member_stub(
        &mut self,
        param: TypeId,
        member: rut_ir::Name,
        params: Vec<TypeId>,
        ret: TypeId,
    ) -> u32 {
        let pname = self
            .template_params
            .iter()
            .find(|(_, row)| *row == param)
            .map(|(n, _)| n.text.to_string())
            .unwrap_or_default();
        // the machine label is the string this site already builds
        let fname: Box<str> = format!("#{pname}.${}", member.text).into();
        let fid = self.funcs.len() as u32;
        self.funcs.push(FuncCode {
            name: fname,
            params,
            ret,
            n_captures: 0,
            regs: vec![],
            argv: vec![],
            labels: vec![],
            code: vec![],
            spans: vec![],
            pos: vec![],
            host: None,
        });
        self.member_stubs.push((fid, param, member));
        fid
    }

    /// Register `concrete` in `inst_data` when its row carries a LOCAL
    /// generic struct's instantiation (`JsonArr<Row>`) that arrived
    /// carried and no value use has minted the inst row yet. A no-op for
    /// every other shape.
    pub fn ensure_local_inst_row(&mut self, concrete: TypeId) {
        if self.inst_data.contains_key(&concrete) {
            return;
        }
        let Some(row) = self.types.try_type_at(concrete) else {
            return;
        };
        let Some(inst) = row.inst.clone() else {
            return;
        };
        let base_id = self
            .types
            .try_type_at(inst.base)
            .map(|b| b.name.id)
            .unwrap_or(row.name.id);
        let Some(d) = self.find_data(base_id) else {
            return;
        };
        if d.generics.is_empty() || inst.args.len() != d.generics.len() {
            return;
        }
        self.inst_data
            .entry(concrete)
            .or_insert((base_id, inst.args));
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
        self.aliases.iter().find(|a| a.name.id == name)
    }

    /// Does an exported inherent row's `params[0]` spell the receiver?
    /// The one-signature law: the wire carries no flag — a receiver
    /// member's first parameter IS the receiver, spelled as the
    /// struct's self row (the struct's own row, or the `#Self`
    /// placeholder for a generic). A static member spells a plain
    /// parameter there.
    pub fn exported_method_takes_self(
        &self,
        target: TypeId,
        m: &rut_ir::program::ExportedMethod,
    ) -> bool {
        let Some(&p0) = m.params.first() else {
            return false;
        };
        if p0 == target {
            return true;
        }
        // the generic struct's `#Self` placeholder row
        matches!(
            self.types.kind(p0),
            TyKind::Param { name } if name.id == sym::SELF_TY
        )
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

    fn request_key(
        &self,
        owner: &str,
        decl: IdentId,
        args: &[TypeId],
        methods: Vec<IdentId>,
        is_fn: bool,
    ) -> InstKey {
        InstKey {
            owner: owner.into(),
            decl,
            args: args.iter().map(|&a| canon(&self.types, a)).collect(),
            methods,
            is_fn,
        }
    }

    /// Route an instantiation request to its declaring package
    /// (deduplicated — one request per `owner + decl + args`).
    pub fn request_inst(&mut self, owner: String, decl: IdentId, args: Vec<TypeId>) {
        let key = self.request_key(&owner, decl, &args, vec![], false);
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
        let key = self.request_key(&owner, decl, &args, vec![method], false);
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
        let key = self.request_key(&owner, name, &args, vec![], true);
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

    /// Do two type ids name the SAME owner-anchored instantiation?
    /// Every unit lays its own mirror row for a foreign instantiation —
    /// distinct ids pre-link, one row at link. The checker's
    /// identity-sensitive comparisons read the ledger: same
    /// `(owner, decl, args)` key, same type. A row this unit only
    /// REGISTERED (a linked dep's returned instantiation) carries no
    /// ledger row — its structural `inst` is its identity here.
    pub fn same_instantiation(&self, a: TypeId, b: TypeId) -> bool {
        if a == b {
            return true;
        }
        let row_of = |ty: TypeId| self.ledger_types.iter().find(|r| r.ty == ty);
        let arg_eq = |x: TypeId, y: TypeId| {
            x == y
                || self.spells_same(x, y)
                || self.name_only_same(x, y)
                || self.same_instantiation(x, y)
        };
        if let (Some(ra), Some(rb)) = (row_of(a), row_of(b)) {
            return ra.owner == rb.owner
                && ra.decl.id == rb.decl.id
                && ra.args.len() == rb.args.len()
                && ra
                    .args
                    .iter()
                    .zip(rb.args.iter())
                    .all(|(x, y)| arg_eq(*x, *y));
        }
        // a row this unit only REGISTERED (a linked dep's returned
        // instantiation) carries no ledger row — compare its structural
        // `(base head, args)` off the row's inst mirror (the `TY_ERR`
        // sentinel base of a bare fallback `Future<T>` row names the
        // row's own base ident).
        let inst_of = |ty: TypeId| -> Option<(IdentId, Vec<TypeId>)> {
            let row = self.types.try_type_at(ty)?;
            let inst = row.inst.as_ref()?;
            let base = if inst.base == TY_ERR {
                row.name.id
            } else {
                self.types
                    .try_type_at(inst.base)
                    .map(|b| b.name.id)
                    .unwrap_or(row.name.id)
            };
            Some((base, inst.args.clone()))
        };
        match (inst_of(a), inst_of(b)) {
            (Some((ba, aa)), Some((bb, ab))) => {
                ba == bb
                    && aa.len() == ab.len()
                    && aa.iter().zip(ab.iter()).all(|(x, y)| arg_eq(*x, *y))
            }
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
        let Some(idx) = self.aliases.iter().position(|a| a.name.id == name) else {
            return;
        };
        match self.aliases[idx].resolved {
            Some(AliasTarget::Pending) => {
                let sp = self.aliases[idx].node.span(self.ast);
                let n = self.aliases[idx].name.text.clone();
                self.err(
                    sp,
                    format!("recursive type alias `{n}` — an alias chain must end at a real type"),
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
                Some(AliasTarget::Ty(t)) => Some((a.name.id, t)),
                _ => None,
            })
            .collect()
    }

    pub fn find_module_const(&self, name: IdentId) -> Option<&ModuleConstRow> {
        self.module_consts.iter().find(|(n, ..)| n.id == name)
    }
    pub fn find_free_fn(&self, name: IdentId) -> bool {
        self.fn_index.iter().any(|n| n.id == name)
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
    /// exports build resolves exported methods' template signatures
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
        env: &[(rut_ir::Name, TypeId)],
        self_ty: Option<TypeId>,
    ) -> TypeId {
        // an annotation that names no env ident is ENV-INDEPENDENT: keyed
        // once, answered once — the partial-env read and the completed-env
        // read are one question
        let key_env: Vec<(rut_ir::Name, TypeId)> = if self.mentions_any(node, env) {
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
    fn mentions_any(&self, node: TyRef, env: &[(rut_ir::Name, TypeId)]) -> bool {
        match node {
            TyRef::Path(h) => h.get(self.ast).segs.iter().any(|seg| {
                env.iter().any(|(g, _)| g.id == seg.name.ident)
                    || seg.generics.iter().any(|g| self.mentions_any(*g, env))
            }),
            TyRef::Self_(_) | TyRef::Error(_) => false,
            TyRef::Fn(h) => {
                let n = h.get(self.ast);
                n.params.iter().any(|p| self.mentions_any(*p, env))
                    || n.ret.is_some_and(|r| self.mentions_any(r, env))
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
        env: &[(rut_ir::Name, TypeId)],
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
            _ => {}
        }
        self.resolve_type(node, env)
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
        let name = rut_ir::Name::new(sym::ARRAY, format!("Array<{}>", self.type_name(elem)));
        self.types.intern(RutType {
            name,
            inst: None,
            kind: TyKind::Array { elem },
        })
    }
    /// `map<K, V>` — the keyed table. The map type lane owns key
    /// admission; this is the plain row mint.
    pub fn mk_map(&mut self, key: TypeId, val: TypeId) -> TypeId {
        let name = rut_ir::Name::new(
            sym::MAP,
            format!("map<{}, {}>", self.type_name(key), self.type_name(val)),
        );
        self.types.intern(RutType {
            name,
            inst: None,
            kind: TyKind::Map { key, val },
        })
    }
    /// The map's one key-admission predicate: the integer primitives,
    /// `bool`, `str`, and `bytes` have a stable equality contract; a
    /// float, record, or any other kind does not. The poison type and a
    /// template placeholder pass silently (their own lane already
    /// diagnosed / has not yet substituted) — the placeholder rides the
    /// one kind-law door `ty_is_placeholder`, whose doc carries the
    /// frame-row rationale this arm once re-spelled inline.
    pub fn map_key_ok(&self, key: TypeId) -> bool {
        if self.ty_is_err(key) || self.is_template_param(key) {
            return true;
        }
        if self.ty_is_placeholder(key) {
            return true;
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
        let desc = self.ifaces[iface_id as usize].clone();
        let tname = desc.name.text.to_string();
        let name = rut_ir::Name::new(sym::IFACE_OBJ, format!("[interface] {tname}"));
        self.types.intern(RutType {
            name,
            inst: None,
            kind: TyKind::IfaceObj {
                iface_id,
                base: desc.base,
                args: desc.args,
            },
        })
    }
    /// `?T` — a nil-able cell (the `mk_array`
    /// shape). The three crossing elems answer their BOOT rows (the
    /// legal-host-returns phase): a source-spelled `?str`/`?bytes`/
    /// `?opaque` and a host row's `-> ?T` are ONE type — the boot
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
        let name = rut_ir::Name::new(sym::OPT, format!("?{}", self.type_name(elem)));
        self.types.intern(RutType {
            name,
            inst: None,
            kind: TyKind::Opt { elem },
        })
    }
    /// `(A, B, ..)` — a record with numeric field names
    pub fn mk_tuple(&mut self, elems: Vec<TypeId>) -> TypeId {
        let name = format!(
            "({})",
            elems
                .iter()
                .map(|&t| self.type_name(t))
                .collect::<Vec<_>>()
                .join(", ")
        );
        let fields = elems
            .into_iter()
            .enumerate()
            .map(|(i, ty)| FieldInfo {
                name: self.mint(&i.to_string()),
                ty,
                vis: FieldVis::Pub,
                is_const: false,
            })
            .collect();
        let row_name = rut_ir::Name::new(sym::TUPLE, name);
        self.types.intern(RutType {
            name: row_name,
            inst: None,
            kind: TyKind::Struct { fields },
        })
    }
    pub fn mk_fn_ty(&mut self, params: Vec<TypeId>, ret: TypeId) -> TypeId {
        let ps: Vec<String> = params
            .iter()
            .map(|&p| self.type_name(p).to_string())
            .collect();
        let name = rut_ir::Name::new(
            sym::FN,
            format!("fn({}) -> {}", ps.join(", "), self.type_name(ret)),
        );
        self.types.intern(RutType {
            name,
            inst: None,
            kind: TyKind::Fn { params, ret },
        })
    }
}

pub type NodeId2 = IdentId;

pub(crate) fn seg_str(ctx: &Ctx, segs: &[PathSeg]) -> String {
    segs.iter()
        .map(|s| ctx.spelling(s.name).to_string())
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
