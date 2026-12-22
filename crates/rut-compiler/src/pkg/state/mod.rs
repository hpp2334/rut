//! Resolve + collect over the flat arena: module symbols,
//! the type table, ifaces & impls (the requires-graph shape lives here),
//! visibility. Body compilation (fused typecheck + codegen — see
//! `pkg::body`, the body compiler's surface) runs over what this pass
//! collects. Errors are Diags; a module with any diag stops before
//! emit.

use rut_ast::lexer::diag::Diag;
use rut_ast::lexer::token::{FloatSuffix, IntSuffix};
use rut_ast::*;
use rut_ir::program::{canon, Canon, ConstVal, FuncCode, IfaceDesc, InstKey};
use rut_ir::types::*;
use rut_ir::{sym, Interner};

use crate::filed::InFile;
use crate::identity::Spec;
use crate::module_tree::{ModuleId, ModuleTree, ReexportEdge};
use crate::pkg::body::asyncfn::AsyncMint;
use crate::pkg::body::{Capture, LambdaSig};
use crate::session::files::{ModuleFileId, ModuleFileSpan, ModuleFiles};
use crate::session::Pkg;

mod conformance;
mod decls;
mod foreigns;
mod labels;
mod mono;
mod names;
mod types;

// The surface's re-exports (the stage-tree law): every item the owner files
// define that is named outside `state/` — the list the compiler produced —
// plus the record's own internal names.
pub(crate) use decls::{
    AliasDecl, AliasTarget, DataDecl, EnumDecl, FieldRow, IfaceDeclInfo, ModuleConstRow,
};
pub(crate) use foreigns::{DepMod, ForeignFn, ForeignGeneric, ForeignGenericFn, Site};
use foreigns::{ForeignEnumRow, ForeignIface, ForeignInherent};
pub(crate) use mono::{FnKey, Inst, InstRequest};
pub(crate) use names::{gate_msg, NameKind};
use types::SigKey;
pub(crate) use types::{float_suffix_ty, int_suffix_ty, numeric_prim};

pub(crate) struct Ctx<'a> {
    /// the unit's module-file map — the package the mount parsed: one
    /// `Doc` per module file, each its own text and tree. Every
    /// position joins its module file (`Ctx::text`), and every decl's
    /// module is the file its position names (`Ctx::mod_of` —
    /// `ModuleFiles::key`). A host row's name is its span's slice,
    /// never an interner read-back.
    pub(crate) files: &'a ModuleFiles,
    /// the session's interner — ONE table per compilation, borrowed
    /// `&mut`: the parse interned here, every dep's ids already resolve,
    /// and synthesized names intern alongside. An id compares across
    /// units; nothing reads a spelling back out of a synthesized id.
    pub(crate) names: &'a mut Interner,
    /// every name the module's `use` statements wrote — the binding
    /// gate for used exports (the prelude is used,
    /// never ambient)
    pub(crate) used: std::collections::HashSet<IdentId>,
    pub(crate) diags: Vec<Diag>,
    /// Names whose binding `let` FAILED (sibling recovery): a later
    /// statement's use of one fails SILENTLY — the real cause is
    /// already on the diag list, and a second diagnostic ("unknown
    /// name") would read as a false error for a name the programmer
    /// plainly declared. Block-scoped: the block loops insert on a
    /// failed `let` and remove at exit, so shadowing and lifetimes
    /// stay exact.
    pub(crate) poisoned: std::collections::HashSet<IdentId>,
    pub(crate) types: TypeTable,
    pub(crate) ifaces: Vec<IfaceDesc>,
    pub(crate) iface_decls: Vec<(IdentId, IfaceDeclInfo)>,
    /// type aliases: `type X = A;` / `type X = A | B;`
    pub(crate) aliases: Vec<AliasDecl>,
    pub(crate) funcs: Vec<FuncCode>,
    pub(crate) consts: Vec<ConstVal>,
    pub(crate) exports: Vec<(rut_ir::Name, u32)>,
    // decl tables
    pub(crate) enums: Vec<(IdentId, EnumDecl)>,
    pub(crate) datas: Vec<(IdentId, DataDecl)>,
    /// the emitted (type, interface) declaration pairs — the ONE table
    /// the vtable fill reads (`build_vtables` walks it wholesale, so a
    /// declared pair fills its row even when no site ever boxes the
    /// value as that interface)
    pub(crate) type_impls: Vec<(TypeId, u32)>,
    /// used types' crossable declared impls (consumer-side iface ids)
    pub(crate) foreign_type_impls: std::collections::HashMap<TypeId, Vec<u32>>,
    /// used generic templates' declared impl rows (iface-object TypeIds)
    pub(crate) foreign_generic_impls: std::collections::HashMap<IdentId, Vec<TypeId>>,
    /// the generic impl templates' parameter names, in declaration order
    /// (the same rows as `foreign_generic_impls`; used when a carried
    /// instantiation's base name was never bound in this file)
    pub(crate) foreign_generic_impl_params: std::collections::HashMap<IdentId, Vec<rut_ir::Name>>,
    /// the generic type's TEMPLATE row, keyed by its base name — registered
    /// for every exported generic so a factory-carried instantiation can
    /// find the inherent surface without a source spelling of the name
    pub(crate) foreign_generic_templates: std::collections::HashMap<IdentId, TypeId>,
    /// the per-type memo behind [`Ctx::declared_impls`]
    decl_impls_cache: std::collections::HashMap<TypeId, Option<Vec<u32>>>,
    /// the carried rows' home spec (the mirror ledger's owner anchor),
    /// keyed by the row's canonical structural identity; the
    /// REQUESTER-CARRIED rows themselves are the table's seed blocks —
    /// [`Ctx::row_is_seed`] reads the block's own marker, the block
    /// index IS the attribution.
    pub(crate) carried_names: std::collections::HashMap<Canon, Spec>,
    /// the requester-carried declared-conformance rows: canonical type
    /// key → interface ids (mapped into THIS unit's table at the seed
    /// attach).
    /// A carried row with a visible proof may cross an interface
    /// boundary; a carried row with none is refused, never admitted into
    /// an empty fill.
    pub(crate) carried_impls: std::collections::HashMap<Canon, Vec<u32>>,
    /// the owner override for the next mirrored method inst (the
    /// carried-type law: the mirror's ledger row names the type's HOME
    /// unit, so link unifies it with the real body)
    pub(crate) pending_mirror_owner: Option<Spec>,
    pub(crate) module_consts: Vec<ModuleConstRow>,
    // name → index maps
    pub(crate) fn_index: Vec<rut_ir::Name>,
    /// free fn decl nodes: (name, Fn node), the node FILED — read
    /// through its own file's tree (the compile dispatch enters its file)
    pub(crate) fn_nodes: Vec<(rut_ir::Name, InFile<Handle<FnNode>>)>,
    /// lambda capture lists, filled when the lambda is created:
    /// the instantiation's fid → one `Capture` per capture. `cell:
    /// Some` marks a promoted binding — the closure shares the
    /// binding's slot cell (the capture law); `None` is the
    /// immediate-slot copy. Fid-keyed (not node-keyed): one lambda
    /// node compiles once per enclosing generic substitution, and
    /// each instantiation's closure carries its own captures-as-typed.
    pub(crate) lambda_info: std::collections::HashMap<u32, Vec<Capture>>,
    /// lambda signatures: the instantiation's fid → (resolved param
    /// types incl. expected-type inference, ret type, the creation
    /// site's substitution). The substitution re-arms the body
    /// compiler's type env — a lambda nested inside a generic
    /// fn/method resolves its annotations (and any lambda it creates)
    /// against the enclosing generics, which its own unit-local Inst
    /// key carries as the instantiation's identity.
    pub(crate) lambda_sigs: std::collections::HashMap<u32, LambdaSig>,
    /// `offer fn` names: the host-callable surface
    pub(crate) offers: Vec<rut_ir::Name>,
    /// the `offer fn` decl nodes (name, Fn node), the node FILED —
    /// index-aligned with [`Ctx::offers`] — the uniqueness gate cites
    /// the first offer's module from these (the name alone cannot:
    /// sibling same-name offers share one IdentId)
    pub(crate) offer_nodes: Vec<(rut_ir::Name, InFile<Handle<FnNode>>)>,
    /// used functions, bound before body compilation:
    /// `(binding site, name)` -> signature + the exporter's
    /// scope-qualified function id. Per-file (the per-file binding
    /// law): a `use` binds ITS OWN file — file A's `use pkga::{dup}`
    /// and file B's `use pkgb::{dup}` are two live bindings. Ambient
    /// primitive rows bind under [`Site::Ambient`], the wildcard site
    /// every module resolves through; the prelude's `pub` fns are
    /// use-gated.
    pub(crate) foreign_fns: std::collections::HashMap<(Site, IdentId), ForeignFn>,
    /// The async weave's mint registry — the first `Ctx` capsule (the
    /// stage-capsule law): the minted machinery's ONE home, its fields
    /// private to [`AsyncMint`](crate::pkg::body::asyncfn::AsyncMint); the
    /// module answers outside questions through its three doors
    /// (`drain`, `vtable_fills`, `frame_of_fut`).
    pub(crate) mint: AsyncMint,
    /// the prelude's primitive numeric methods: method
    /// name → `(receiver prim, lowering id)` — ambient on primitives
    pub(crate) builtin_impls:
        std::collections::HashMap<IdentId, Vec<(TypeId, rut_ir::ops::Intrinsic)>>,
    /// used constants (native modules: `calc::PI`):
    /// `(binding site, name)` -> (type, bits) — per-file
    pub(crate) foreign_consts: std::collections::HashMap<(Site, IdentId), (TypeId, u64)>,
    /// used types: `(binding site, name)` -> the exporter's
    /// scope-qualified type id — per-file (the binding law)
    pub(crate) foreign_types: std::collections::HashMap<(Site, IdentId), TypeId>,
    /// intrinsic types bound from used modules' exports (the v36
    /// linkage flag): the literal ban and the hidden-slot law read this
    /// set (a local intrinsic decl is answered by [`DataDecl::linkage`]).
    pub(crate) intrinsic_types: std::collections::HashSet<TypeId>,
    /// used prelude builtin ifaces: name -> contract
    /// ifaces a used module's exports carry:
    /// name -> the descriptor registered in this module's table. The
    /// name binds only when the module used it — the use-both gate.
    pub(crate) foreign_iface_decls: std::collections::HashMap<IdentId, ForeignIface>,
    /// trait impls registered by used modules' exports
    /// used enums (the linkable-structs phase): `(binding site, name)`
    /// → (the enum's type id, its members as bound) — a used enum's
    /// member paths (`EncodeErrorKind.Depth`) resolve through this
    /// registry; the descriptor row itself rides the carried type
    /// block. Per-file (the binding law).
    pub(crate) foreign_enums: std::collections::HashMap<(Site, IdentId), ForeignEnumRow>,
    /// inherent-method rows bound from used modules' exports (the
    /// linkable-structs phase): the struct-method rows a consumer's
    /// `b.append(..)` / `Logger.new(..)` resolve through
    pub(crate) foreign_inherents: Vec<ForeignInherent>,
    /// generic fns bound from used modules' exports:
    /// `(binding site, name)` → the placeholder signature + parameter
    /// names. The call mints the mirror instantiation and requests the
    /// body from the owner. Per-file (the binding law).
    pub(crate) foreign_generic_fns: std::collections::HashMap<(Site, IdentId), ForeignGenericFn>,
    /// The intrinsic table's native host rows (v36): registration KEY →
    /// `(params, ret)` — `compile_host_thunk` mints the bodyless
    /// `FuncCode` with `host` naming the engine's pre-bound row.
    pub(crate) native_thunks: std::collections::HashMap<Box<str>, (Vec<TypeId>, TypeId)>,
    /// The unit's OWN host rows, keyed by the registration string
    /// (`pkg::path::name`) → the wire `(params, ret)`: recorded
    /// by the unit lay's `host::collect` walk (and idempotently by the
    /// local call lane), read by `compile_host_thunk` — a declared
    /// row's thunk is the bodyless `FuncCode` whose `host` names
    /// the registration string the embedder binds.
    pub(crate) host_row_sigs: std::collections::HashMap<Box<str>, (Vec<TypeId>, TypeId)>,
    /// Dep modules bound by a use (`use calc::{ math }`) — the
    /// module-qualified access forms (`math::sqrt(x)`, `math::PI`, and
    /// the pkg-rooted `calc::math::sqrt(x)`) resolve through these
    /// rows. Keyed `(binding site, module name)`; the pkg-name root
    /// binds ambient (a declared dep's tree is the whole unit's naming,
    /// like the trait lane). Per-file for the module spellings.
    pub(crate) foreign_mods: std::collections::HashMap<(Site, IdentId), DepMod>,
    /// instantiated generic types: id -> (decl, type args)
    pub(crate) inst_data: std::collections::HashMap<TypeId, (IdentId, Vec<TypeId>)>,
    /// monomorphization cache: (decl, type args) -> id
    pub(crate) type_inst: std::collections::HashMap<(IdentId, Vec<TypeId>), TypeId>,
    /// generic-trait instantiation cache: (trait, type args) -> trait id
    pub(crate) iface_inst: std::collections::HashMap<(IdentId, Vec<TypeId>), u32>,
    /// the async handle's closed vocabulary: the prelude's `Future<T>`
    /// struct
    /// instantiation → its element (the `h` box erases the frame, so the
    /// element has no structural home in the struct row).
    pub(crate) future_elems: std::collections::HashMap<TypeId, TypeId>,
    /// the prelude's `Future<T>` generic template, recorded from the
    /// compiled prelude exports whether or not this file spelled the
    /// name — the weave mints struct instances without a source `use`.
    pub(crate) future_generic: Option<ForeignGeneric>,
    /// the await shell: a canonical five-field frame view keyed by the
    /// answer element. `await` unwraps the struct's `h` box and types the
    /// result with this row (the engine frame's fixed prefix; the
    /// engine's field indexing needs the static shape).
    pub(crate) future_frames: std::collections::HashMap<TypeId, TypeId>,
    /// this unit's own pkg spec (= the module name). Every decl's
    /// origin IS its module — source crosses no boundary since the
    /// linkable-structs phase retired splicing, so the orphan rule's
    /// inputs are this spec and the bound names' exporters
    /// ([`Ctx::foreign_origins`]).
    pub(crate) own_spec: Spec,
    /// The capability keys THIS unit's own manifest declares
    /// (`Builtin::declared_keys()`) — the declaring side's half of the
    /// capability contract: an own-export row of a module whose path
    /// names a declared key carries that key (the row property is laid
    /// once by the declaring side; the importing unit asks its OWN
    /// manifest at the bind).
    pub(crate) declared_keys: Vec<&'static str>,
    /// THIS unit is the engine's own tree (the marker, set by the
    /// embedded constructor and adopted for byte-identical trees) — the
    /// one key of every engine privilege.
    pub(crate) engine_builtin: bool,
    /// The module tree: the file layout + scope tree this compilation
    /// resolves against — the package's own layout, borrowed (flat for
    /// single-file packages).
    pub(crate) mods: &'a ModuleTree,
    /// The module currently being resolved/compiled: set per collected
    /// item (its declaring file), per compiled fn/method body (its
    /// decl's file), and around every on-behalf-of-a-decl resolution
    /// (fields, signatures, surfaces). `ModuleId::ROOT` = the pkg root.
    pub(crate) cur_mod: ModuleId,
    /// Every `use`-bound name → the modules whose files bound it
    /// (uses are per file: the binding gate for exports used from
    /// other packages). Empty = flat (the unit's own uses gate
    /// everything, exactly as before).
    pub(crate) use_sites: std::collections::HashMap<IdentId, Vec<ModuleId>>,
    /// The FIRST spelling of every file-scope name — the one-name
    /// registry (the per-file one-name law): `(module, name)` →
    /// (the binding kind, the item's span, the use head when the
    /// binder is a `use` leaf). Keyed per FILE (module ↔ file is 1:1),
    /// so sibling modules never meet. Every collect pass writes it in
    /// order (uses → types/`mod` edges → fns/consts); the SECOND
    /// registration errors, citing the first.
    pub(crate) one_name:
        std::collections::HashMap<(ModuleId, IdentId), (NameKind, ModuleFileSpan, Option<String>)>,
    /// The packages this unit's `use` statements name — a qualified
    /// head that names one of these is the cross-package spelling the
    /// position grammar refuses, and the diagnostic names the use fix.
    pub(crate) used_pkgs: std::collections::HashSet<String>,
    /// The own-package `use` bindings (the intra-package import):
    /// `(binding module, name)` → the target module node, recorded by
    /// the graph compiler's validated own lane. A bare name bound by
    /// `use imp::{ X }` resolves through the TARGET module's decls in
    /// the file whose `use` wrote it — the dep exports' per-file law,
    /// pointed inside the package.
    pub(crate) own_uses: std::collections::HashMap<(ModuleId, IdentId), ModuleId>,
    /// the origin pkg of every bound (used) name: a used
    /// type's or trait's DECLARING pkg, recorded beside the binding —
    /// the origin map covers only spliced text, a linked dep contributes
    /// no text, so its names carry their exporter's spec here
    pub(crate) foreign_origins: std::collections::HashMap<IdentId, Spec>,
    /// the prelude's import-gated `pub` names, keyed by IdentId — a
    /// resolution miss that hits it names the fix: `use builtin::{ Name }`.
    /// Filled from the compiled prelude exports' rows.
    pub(crate) pub_prelude: std::collections::HashSet<IdentId>,
    /// every value-lane name the mounted dep exports carry (fns,
    /// generic fns, consts, types) — the terminal-miss hint's input:
    /// a name in here that no `use` bound in this file spells the
    /// exact fix ("no `use` statement names it") instead of a plain
    /// unknown-name.
    pub(crate) dep_exports: std::collections::HashSet<IdentId>,
    // instantiation queue
    pub(crate) inst_map: std::collections::HashMap<Inst, u32>,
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
    pub(crate) decl_owner: std::collections::HashMap<IdentId, Spec>,
    /// generic templates bound from used modules' surfaces (see
    /// [`ForeignGeneric`])
    pub(crate) foreign_generics: std::collections::HashMap<IdentId, ForeignGeneric>,
    /// requests this unit routed to declaring packages (see
    /// [`InstRequest`]) — deduplicated, emission order
    pub(crate) inst_requests: Vec<InstRequest>,
    requests_seen: std::collections::HashSet<InstKey>,
    /// instantiations the graph seeded into this unit (the owner side of
    /// a request): `(decl id, args, the method ids whose bodies ride the
    /// request)` — materialized after collect, before the compile roots
    pub(crate) seeded_insts: Vec<(IdentId, Vec<TypeId>, Vec<IdentId>)>,
    /// the graph-seeded GENERIC FN bodies: `(fn id, type arguments)`
    /// — the owner side of a consumer's mirrored fn call
    pub(crate) seeded_fns: Vec<(IdentId, Vec<TypeId>)>,
    /// the instantiation ledger rows this unit minted (type + fn) —
    /// copied onto the Program for link's unification
    pub(crate) ledger_types: Vec<rut_ir::program::InstTy>,
    pub(crate) ledger_fns: Vec<rut_ir::program::InstFn>,
    /// The template window (v22): the (parameter, `#<param>` placeholder
    /// row) pairs of the generic decl whose TEMPLATE the pass is
    /// compiling. Inside the window, a bound-member call the placeholder
    /// row cannot resolve (`T::decode(r)` / `v.encode(w)`) mints a
    /// bodyless STUB instead — the wire's `TemplateRow` records it and
    /// the link-side materialization resolves each against the concrete
    /// argument's own surface. Empty outside the pass.
    pub(crate) template_params: Vec<(rut_ir::Name, TypeId)>,
    /// The bound-member stubs minted during the template window:
    /// `(stub fid, parameter placeholder row, member name)`.
    pub(crate) member_stubs: Vec<(u32, TypeId, rut_ir::Name)>,
    /// The template window's first fid (v22): every func at or above it
    /// compiles as a TEMPLATE (its substitution is the placeholder
    /// rows). `u32::MAX` outside the pass — no body is a template.
    pub(crate) template_first_fid: u32,

    /// The instantiation span currently resolving a generic record's
    /// template fields (the map key-admission deferral): while set, a
    /// concrete `map<bad-key, V>` is MINTED without diagnosing so
    /// `check_map_field_keys` reports once at the instantiation that
    /// created it, never at the field's declaration spelling.
    pub(crate) map_key_instantiation: Option<ModuleFileSpan>,
}

/// The compiler-pass result: `Err(())` means a diag has already been
/// recorded in the shared table — the diags ARE the report; the unit
/// is the contract, never a missing error type. `TyKind::Err` rides
/// beside them as the in-table poison: minted by every failing type
/// resolution (the failure's own diag emitted at the mint), quiet in
/// every later lane — no diagnostic is ever minted FROM it — and
/// never checked as a real type (`widens` accepts it unconditionally,
/// the verdict lanes skip it).
pub(crate) type TcResult<T> = Result<T, ()>;

// ---- the pre-`Ctx` lanes' mints ----
// The mount's use rows, the graph walk's dep tables, the closure check
// and the demand-side host rows run BEFORE a `Ctx` exists: they hold
// `&ModuleFiles` and answer positions off the map — the same joins
// [`Ctx::name_at`] / [`Ctx::spelling`] spell inside a walk. A position
// is minted FILED at the map's own doors; a file is entered only by a
// walk, never here.

impl<'a> Ctx<'a> {
    /// The checker, built whole over the package the mount parsed: the
    /// `ModuleFiles` map (the tree and each module file's own text —
    /// one artifact, read not owned), the package's own layout (the
    /// scope tree the file-module laws read — borrowed, never owned),
    /// the manifest's capability keys and the engine marker. Borrows
    /// the SESSION's interner — the one table the whole compilation
    /// shares (the mount interned the map's names here, every dep's
    /// exports already carry ids from it, so nothing bridges two tables
    /// by text). Synthesized names intern here; the emitted `Program`
    /// carries a clone (the transitional stamp the VM reads until the
    /// label law lands).
    pub(crate) fn new(pkg: &'a Pkg, scope: rut_ir::ScopeId, names: &'a mut Interner) -> Ctx<'a> {
        Ctx {
            files: &pkg.files,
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
            foreign_fns: std::collections::HashMap::new(),
            // the async weave's mint registry, built whole (the
            // stage-capsule law: the capsule's constructor is the one
            // way it comes to exist)
            mint: AsyncMint::new(),
            builtin_impls: std::collections::HashMap::new(),
            foreign_consts: std::collections::HashMap::new(),
            foreign_types: std::collections::HashMap::new(),
            intrinsic_types: std::collections::HashSet::new(),
            foreign_iface_decls: std::collections::HashMap::new(),
            foreign_type_impls: std::collections::HashMap::new(),
            foreign_generic_impls: std::collections::HashMap::new(),
            foreign_generic_impl_params: std::collections::HashMap::new(),
            foreign_generic_templates: std::collections::HashMap::new(),
            type_impls: Vec::new(),
            decl_impls_cache: std::collections::HashMap::new(),
            carried_names: std::collections::HashMap::new(),
            carried_impls: std::collections::HashMap::new(),
            pending_mirror_owner: None,
            foreign_inherents: Vec::new(),
            foreign_enums: std::collections::HashMap::new(),
            foreign_generic_fns: std::collections::HashMap::new(),
            native_thunks: std::collections::HashMap::new(),
            host_row_sigs: std::collections::HashMap::new(),
            foreign_mods: std::collections::HashMap::new(),
            inst_data: std::collections::HashMap::new(),
            type_inst: std::collections::HashMap::new(),
            iface_inst: std::collections::HashMap::new(),
            future_elems: std::collections::HashMap::new(),
            future_generic: None,
            future_frames: std::collections::HashMap::new(),
            own_spec: pkg.spec.clone(),
            // the participation contract's taker half: the capability
            // keys THIS unit's own manifest declares — the declaring
            // side reads them at the export lay (the gated origin)
            declared_keys: pkg.manifest.builtin.declared_keys(),
            // the engine-only exemptions' identity key: THIS unit is the
            // engine's `builtin` tree (the marker the embedded
            // constructors set — never the user-controlled spec string)
            engine_builtin: pkg.engine_builtin,
            // the file-module inputs (phase 3): the file layout + scope
            // tree this unit resolves against (flat for single-file
            // packages) — the package's own layout, borrowed
            mods: &pkg.layout,
            cur_mod: ModuleId::ROOT,
            use_sites: std::collections::HashMap::new(),
            one_name: std::collections::HashMap::new(),
            used_pkgs: std::collections::HashSet::new(),
            own_uses: std::collections::HashMap::new(),
            foreign_origins: std::collections::HashMap::new(),
            pub_prelude: std::collections::HashSet::new(),
            dep_exports: std::collections::HashSet::new(),
            inst_map: std::collections::HashMap::new(),
            queue: Vec::new(),
            sig_memo: std::collections::HashMap::new(),
            decl_owner: std::collections::HashMap::new(),
            foreign_generics: std::collections::HashMap::new(),
            inst_requests: Vec::new(),
            requests_seen: std::collections::HashSet::new(),
            seeded_insts: Vec::new(),
            seeded_fns: Vec::new(),
            ledger_types: Vec::new(),
            ledger_fns: Vec::new(),
            template_params: Vec::new(),
            member_stubs: Vec::new(),
            template_first_fid: u32::MAX,
            map_key_instantiation: None,
        }
    }

    // ---- the tree's read doors ----

    /// the file `cur_mod` names — every module a walk enters is a
    /// mounted file's module (the mount binds each row 1:1)
    pub(crate) fn cur_file(&self) -> ModuleFileId {
        self.mods
            .file_of(self.cur_mod)
            .expect("cur_mod is a mounted file's module")
    }

    /// enter a file's scope: the one way a walk changes file — `cur_mod`
    /// names it and [`Ctx::ast`] is its tree
    pub(crate) fn enter(&mut self, file: ModuleFileId) {
        self.cur_mod = self
            .mods
            .at_file(file)
            .expect("every module file of the unit's package is a mounted row of its tree");
    }

    /// the tree of the file `cur_mod` names — THE read door for a bare
    /// handle (a local of the walk in progress)
    pub(crate) fn ast(&self) -> &'a Ast {
        self.files.ast(self.cur_file())
    }

    /// a typed handle's own range, filed under the walk's file (a bare
    /// handle is a local of the walk in progress)
    pub(crate) fn at<T: NodeStore>(&self, h: Handle<T>) -> ModuleFileSpan {
        let sp = h.span(self.ast());
        InFile::new(self.cur_file(), sp)
    }

    /// a slot-enum value's own range, filed under the walk's file
    /// (`ItemRef`/`ExprRef`/`TyRef`/… through `.any()`)
    pub(crate) fn at_any(&self, h: AnyHandle) -> ModuleFileSpan {
        let sp = h.span(self.ast());
        InFile::new(self.cur_file(), sp)
    }

    /// a tree name's own range, filed under the walk's file
    pub(crate) fn name_at(&self, n: rut_ast::Name) -> ModuleFileSpan {
        InFile::new(self.cur_file(), n.span)
    }

    /// Run `f` with the checker resolving in `m`: the module a
    /// signature resolves in, saved and restored around the call —
    /// the pipeline's per-decl resolution sites share this one
    /// window.
    pub(crate) fn in_mod<T>(&mut self, m: ModuleId, f: impl FnOnce(&mut Self) -> T) -> T {
        let saved = self.cur_mod;
        self.cur_mod = m;
        let out = f(self);
        self.cur_mod = saved;
        out
    }

    /// A diagnostic row at a position — born with its module file's key;
    /// the "no position" sentinel stays bare.
    pub(crate) fn diag(&self, at: ModuleFileSpan, msg: impl Into<String>) -> Diag {
        if at.is_none() {
            Diag::new(at.span(), msg)
        } else {
            self.files.diag(at, msg)
        }
    }

    pub(crate) fn err(&mut self, at: ModuleFileSpan, msg: impl Into<String>) {
        self.diags.push(self.diag(at, msg));
    }

    /// The poisoned-binding check: `true` when `name` names a binding
    /// whose `let` statement failed. The use site fails SILENTLY — the
    /// real cause is already on the diag list, and a second diagnostic
    /// ("unknown name") would read as a false error for a name the
    /// programmer plainly declared.
    pub(crate) fn poisoned(&self, name: rut_ir::IdentId) -> bool {
        self.poisoned.contains(&name)
    }

    /// The source door: an AST name's own spelling, sliced from the
    /// module file it was written in. This is where a row's label
    /// comes from when the source `rut_ast::Name` is in hand.
    pub(crate) fn spelling(&self, n: rut_ast::Name) -> &str {
        self.text(self.name_at(n))
    }

    /// A position's text — the module file it belongs to, sliced at its
    /// range.
    pub(crate) fn text(&self, at: ModuleFileSpan) -> &str {
        self.files.text(at)
    }

    /// A source name paired with its spelling as an IR row label.
    pub(crate) fn ir_name(&self, n: rut_ast::Name) -> rut_ir::Name {
        rut_ir::Name::new(n.ident, self.spelling(n))
    }

    /// Mint a synthesized name: intern the spelling AND spell the
    /// row label from the text the mint site already built — never read
    /// back out of the id.
    pub(crate) fn mint(&mut self, s: &str) -> rut_ir::Name {
        let id = self.intern(s);
        rut_ir::Name::new(id, s)
    }

    // ---- the param lane's v1-parity accessors ----
    // v2 params are SLOTS (`ParamRef`); the v1 `MemberKind::Param(..)` /
    // `MemberKind::SelfParam(..)` matches restated as two questions.

    /// A param slot's annotation node — `Some` only for a named
    /// `Param` that spells a type. `p` is a LOCAL of the walk in
    /// progress (read through the walk's tree); a param of another
    /// file's decl reads through that file's tree
    /// ([`Ctx::param_ty_in`]).
    pub(crate) fn param_ty(&self, p: ParamRef) -> Option<TyRef> {
        self.param_ty_in(self.ast(), p)
    }

    /// [`Ctx::param_ty`] against an EXPLICIT tree — the read door for a
    /// param node of a file the walk has not entered (a callee's decl
    /// read before its window opens).
    pub(crate) fn param_ty_in(&self, ast: &Ast, p: ParamRef) -> Option<TyRef> {
        match p {
            ParamRef::Param(h) => h.get(ast).ty,
            _ => None,
        }
    }

    /// A param slot's `self`-ness — `true` for a `self` receiver,
    /// `false` for anything else.
    pub(crate) fn is_self_param(&self, p: ParamRef) -> bool {
        matches!(p, ParamRef::SelfParam(_))
    }

    /// Intern a synthesized name (type instantiations, trait shapes).
    /// Source identifiers are interned by the parser — never call this
    /// for them.
    pub(crate) fn intern(&mut self, s: &str) -> IdentId {
        self.names.intern(s)
    }

    /// look a name up in the interner
    pub(crate) fn lookup_name(&self, s: &str) -> Option<IdentId> {
        self.names.lookup(s)
    }
}
