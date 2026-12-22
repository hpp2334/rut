//! The one-name registry, module-scoped lookup, visibility, and the capability gate's message.

use super::*;

/// The binder kinds the one-name registry distinguishes — the
/// duplicate diagnostic's citation word (`the <word> already declares
/// it in this file`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NameKind {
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
    pub(crate) fn word(self) -> &'static str {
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

impl<'a> Ctx<'a> {
    /// The prelude's not-in-scope diagnostic: an import-gated prelude
    /// `pub` name names the fix exactly —
    /// `` `DisposalContext` is not in scope — `use builtin::{ DisposalContext }` ``.
    /// `None` when `n` is not one — the caller keeps its ordinary
    /// message (retired names are ordinary identifiers: they fall to
    /// the caller's plain unknown-name diagnostic). Every prelude name
    /// that can MISS is gated under the ambient-vocabulary law — the
    /// one ambient prelude name (`opaque`) resolves as a type head, so
    /// no ambient lane reaches this door.
    pub(crate) fn not_in_prelude_scope(&self, n: rut_ast::Name) -> Option<String> {
        self.pub_prelude.contains(&n.ident).then(|| {
            let name = self.spelling(n);
            format!("`{name}` is not in scope — `use builtin::{{ {name} }}`")
        })
    }

    /// The `__builtin_*` namespace law: the compiler-internal words are
    /// spellable only inside the engine package. `Some(msg)` when the
    /// name is a `__builtin_*` spelling outside it — the caller puts it
    /// in place of its ordinary miss diagnostic (the keyword's own
    /// lowering and every name terminal check it the same way).
    pub(crate) fn builtin_spelling_err(&self, name: rut_ast::Name) -> Option<String> {
        // the exemption follows the engine's own tree's identity (the
        // marker) — never the spec string
        if self.engine_builtin {
            return None;
        }
        self.spelling(name).starts_with("__builtin_").then(|| {
            "`__builtin_*` is a compiler builtin — only `builtin` may spell it".to_string()
        })
    }

    /// The keyword form (`__builtin_typeof`) has no source `Name`
    /// token in the tree; its fixed well-known id answers the same law.
    pub(crate) fn builtin_spelling_err_id(&self, n: IdentId) -> Option<String> {
        if self.engine_builtin {
            return None;
        }
        (n == sym::BUILTIN_TYPEOF).then(|| {
            "`__builtin_*` is a compiler builtin — only `builtin` may spell it".to_string()
        })
    }

    // ---- file-module resolution helpers (phase 3) ----

    /// The module node a declaration belongs to — the tree bridge's
    /// read for the module file its position names.
    pub(crate) fn mod_of(&self, at: ModuleFileSpan) -> ModuleId {
        self.mods
            .at_file(at.file)
            .expect("every module file of the unit's package is a mounted row of its tree")
    }

    /// The capability a row of module `id` belongs to: `Some(key)` iff THIS unit is the engine's own
    /// tree AND the module's path names a key its own manifest declares.
    pub(crate) fn capability(&self, id: ModuleId) -> Option<&'static str> {
        if !self.engine_builtin {
            return None;
        }
        let key = self.mods.key(id);
        self.declared_keys
            .iter()
            .copied()
            .find(|k| *k == key.as_str())
    }

    /// The visibility predicate (the flat `is_pub = vis == Vis::Pub`
    /// grown up): may `from` see a decl declared in `def_mod` with
    /// visibility `vis`? [`ModuleTree::vis_crosses`] is the one law.
    pub(crate) fn vis_crosses(&self, from: ModuleId, def_mod: ModuleId, vis: Vis) -> bool {
        self.mods.vis_crosses(from, def_mod, vis)
    }

    /// The qualified-head walk: `name` must be a `mod` child of the
    /// current module or of one of its ancestors, nearest scope wins.
    /// Answers the child node. One extra law: the unit's OWN pkg name
    /// names the root module (the only spelling that reaches the root's
    /// decls from a child — `pkg::helper` from `pkg/grid`). The shared
    /// law [`ModuleTree::head`] is the one home; this reads the ctx's
    /// tree and spec into it.
    pub(crate) fn resolve_mod_head(&self, from: ModuleId, name: rut_ast::Name) -> Option<ModuleId> {
        self.mods.head(from, self.spelling(name))
    }

    /// Walk a qualified path's INTERIOR segments as child mods: each
    /// must be a `mod` child of the module the previous segment
    /// resolved to. Answers the final module; `Err` names the first
    /// segment that is not a module there, with the node walked so far.
    /// The shared law [`ModuleTree::walk`] is the one home; this reads
    /// the ctx's tree into it and maps the failing index back to its
    /// identifier.
    pub(crate) fn walk_mod_path(
        &self,
        start: ModuleId,
        segs: &[PathSeg],
    ) -> Result<ModuleId, (rut_ast::Name, ModuleId)> {
        let segs_txt: Vec<&str> = segs.iter().map(|s| self.spelling(s.name)).collect();
        self.mods
            .walk(start, &segs_txt)
            .map_err(|(i, cur)| (segs[i].name, cur))
    }

    /// Is the name use-bound by the CURRENT file? The STRICT per-file
    /// gate — the ambient arm is gone (the per-file binding law): a
    /// name no `use` wrote is bound nowhere. Serves the lanes whose
    /// tables stay unit-global by law (iface descriptors, generic
    /// templates — impls may live in a different module than their
    /// trait); every re-keyed value-lane table answers per-file through
    /// its `(site, name)` key instead. An own-package binding claims
    /// the name for its file: the dep lanes must not bind it there.
    pub(crate) fn use_bound_in_file(&self, name: IdentId) -> bool {
        if self.own_uses.contains_key(&(self.cur_mod, name)) {
            return false;
        }
        self.use_sites
            .get(&name)
            .is_some_and(|sites| sites.contains(&self.cur_mod))
    }

    /// The module an own-package `use` binding in the CURRENT file
    /// targets — `use imp::{ X }` in the root targets `imp`. `None` =
    /// the name is not own-bound here (the dep lanes carry on).
    pub(crate) fn own_use_target(&self, name: IdentId) -> Option<ModuleId> {
        self.own_uses.get(&(self.cur_mod, name)).copied()
    }

    /// A free fn declared in the CURRENT module (single-seg call /
    /// fn-value resolution). The flat path is unchanged: no layout,
    /// every fn answers.
    pub(crate) fn fn_is_here(&self, name: IdentId) -> bool {
        match self.fn_nodes.iter().find(|(n, _)| n.id == name) {
            Some((_, node)) => self.mod_of(node.span(self.files)) == self.cur_mod,
            None => false,
        }
    }

    /// An enum declared in module `m` (the mod-gated lookup family the
    /// resolution ladders read — `m` is the module a qualified path
    /// resolved to, or the current module for single-seg names).
    pub(crate) fn enum_in(&self, m: ModuleId, name: IdentId) -> Option<EnumDecl> {
        let find = |m: ModuleId| {
            self.enums
                .iter()
                .find(|(n, d)| *n == name && self.mod_of(d.node.span(self.files)) == m)
                .map(|(_, d)| d.clone())
        };
        find(m).or_else(|| find(self.reexport_declaring(m, name)?))
    }

    /// The current module's enum (single-seg resolution).
    pub(crate) fn enum_here(&self, name: IdentId) -> Option<EnumDecl> {
        self.enum_in(self.cur_mod, name)
    }

    /// The current module's struct (single-seg resolution).
    pub(crate) fn data_here(&self, name: IdentId) -> Option<DataDecl> {
        self.data_in(self.cur_mod, name)
    }

    /// The current module's interface (single-seg resolution).
    pub(crate) fn iface_here(&self, name: IdentId) -> Option<IfaceDeclInfo> {
        self.iface_in(self.cur_mod, name)
    }

    /// The current module's type alias (single-seg resolution).
    pub(crate) fn alias_here(&self, name: IdentId) -> Option<AliasDecl> {
        self.alias_in(self.cur_mod, name)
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
        if home == ModuleId::ROOT {
            // the ROOT module: the use head is the package's own name
            // (the only spelling that reaches the root — a scoped
            // package is the only place this hint can fire)
            let head = format!("`use {}::{{ {n} }}`", self.own_spec.pkg());
            return Some(format!(
                "`{n}` is declared in the root module ({}) — bind it with {head}",
                self.mods.display(home),
            ));
        }
        let home_key = self.mods.key(home);
        let q = home_key.replace('/', "::");
        Some(format!(
            "`{n}` is declared in module `{home_key}` ({}) — bind it with `use {q}::{{ {n} }}` (or qualify: `{q}::{n}`)",
            self.mods.display(home),
        ))
    }

    /// The "bound elsewhere" hint: the name rides another file's
    /// `use` — write the `use` in this file. An own-package binding
    /// says where the name comes from (imported there from module X).
    pub(crate) fn use_elsewhere_hint(&self, name: rut_ast::Name) -> Option<String> {
        let sites = self.use_sites.get(&name.ident)?;
        let other = *sites.iter().find(|m| **m != self.cur_mod)?;
        let where_ = if other == ModuleId::ROOT {
            "the root module".to_string()
        } else {
            format!("module `{}`", self.mods.key(other))
        };
        let note = match self.own_uses.get(&(other, name.ident)) {
            Some(target) => format!(" (imported there from module `{}`)", self.mods.key(*target)),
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

    /// The DECLARING module when `m` re-exports `name` — law 5's one
    /// walk, the rows are the tree's own. `None` = `m` has no row for
    /// the name (it is the module's own business) or the edge cycles /
    /// leaves the package.
    fn reexport_declaring(&self, m: ModuleId, name: IdentId) -> Option<ModuleId> {
        let name_text = self.any_text(name);
        match self.mods.reexport_edge(m, &name_text) {
            ReexportEdge::Declaring(d) if d != m => Some(d),
            _ => None,
        }
    }

    /// A struct declared in module `m`.
    pub(crate) fn data_in(&self, m: ModuleId, name: IdentId) -> Option<DataDecl> {
        let find = |m: ModuleId| {
            self.datas
                .iter()
                .find(|(n, d)| *n == name && self.mod_of(d.node.span(self.files)) == m)
                .map(|(_, d)| d.clone())
        };
        find(m).or_else(|| find(self.reexport_declaring(m, name)?))
    }

    /// An interface declared in module `m`.
    pub(crate) fn iface_in(&self, m: ModuleId, name: IdentId) -> Option<IfaceDeclInfo> {
        let find = |m: ModuleId| {
            self.iface_decls
                .iter()
                .find(|(n, d)| *n == name && self.mod_of(d.node.span(self.files)) == m)
                .map(|(_, d)| d.clone())
        };
        find(m).or_else(|| find(self.reexport_declaring(m, name)?))
    }

    /// A type alias declared in module `m`.
    pub(crate) fn alias_in(&self, m: ModuleId, name: IdentId) -> Option<AliasDecl> {
        let find = |m: ModuleId| {
            self.aliases
                .iter()
                .find(|a| a.name.id == name && self.mod_of(a.node.span(self.files)) == m)
                .cloned()
        };
        find(m).or_else(|| find(self.reexport_declaring(m, name)?))
    }

    /// A free fn declared in module `m` — the node FILED.
    pub(crate) fn fn_in(&self, m: ModuleId, name: IdentId) -> Option<InFile<Handle<FnNode>>> {
        let find = |m: ModuleId| {
            self.fn_nodes
                .iter()
                .find(|(n, node)| n.id == name && self.mod_of(node.span(self.files)) == m)
                .map(|(_, node)| *node)
        };
        find(m).or_else(|| find(self.reexport_declaring(m, name)?))
    }

    /// A module `let` declared in module `m`.
    pub(crate) fn const_in(&self, m: ModuleId, name: IdentId) -> Option<ModuleConstRow> {
        let find = |m: ModuleId| {
            self.module_consts
                .iter()
                .find(|(n, _, init, _)| n.id == name && self.mod_of(init.span(self.files)) == m)
                .cloned()
        };
        find(m).or_else(|| find(self.reexport_declaring(m, name)?))
    }

    /// Where does `name` live, if anywhere? The "declared elsewhere"
    /// hint's lookup: the first module whose tables declare it. `None`
    /// when the name is genuinely unknown (the caller keeps its plain
    /// unknown-name diagnostic).
    pub(crate) fn decl_home(&self, name: IdentId) -> Option<ModuleId> {
        if let Some((_, d)) = self.datas.iter().find(|(n, _)| *n == name) {
            return Some(self.mod_of(d.node.span(self.files)));
        }
        if let Some((_, d)) = self.enums.iter().find(|(n, _)| *n == name) {
            return Some(self.mod_of(d.node.span(self.files)));
        }
        if let Some((_, d)) = self.iface_decls.iter().find(|(n, _)| *n == name) {
            return Some(self.mod_of(d.node.span(self.files)));
        }
        if let Some(a) = self.aliases.iter().find(|a| a.name.id == name) {
            return Some(self.mod_of(a.node.span(self.files)));
        }
        if let Some((_, node)) = self.fn_nodes.iter().find(|(n, _)| n.id == name) {
            return Some(self.mod_of(node.span(self.files)));
        }
        if let Some((_, _, init, _)) = self.module_consts.iter().find(|(n, ..)| n.id == name) {
            return Some(self.mod_of(init.span(self.files)));
        }
        None
    }

    /// The type-table home (enum/data/iface/alias only) — the
    /// conservative cross-module duplicate message's lookup, and the
    /// qualified-leaf miss hint's "it lives in module X" clause.
    pub(crate) fn type_home(&self, name: IdentId) -> Option<ModuleId> {
        if let Some((_, d)) = self.datas.iter().find(|(n, _)| *n == name) {
            return Some(self.mod_of(d.node.span(self.files)));
        }
        if let Some((_, d)) = self.enums.iter().find(|(n, _)| *n == name) {
            return Some(self.mod_of(d.node.span(self.files)));
        }
        if let Some((_, d)) = self.iface_decls.iter().find(|(n, _)| *n == name) {
            return Some(self.mod_of(d.node.span(self.files)));
        }
        if let Some(a) = self.aliases.iter().find(|a| a.name.id == name) {
            return Some(self.mod_of(a.node.span(self.files)));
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
        let here = self.cur_mod;
        self.enums
            .iter()
            .any(|(n, d)| *n == name && self.mod_of(d.node.span(self.files)) != here)
            || self
                .datas
                .iter()
                .any(|(n, d)| *n == name && self.mod_of(d.node.span(self.files)) != here)
            || self
                .iface_decls
                .iter()
                .any(|(n, d)| *n == name && self.mod_of(d.node.span(self.files)) != here)
            || self
                .aliases
                .iter()
                .any(|a| a.name.id == name && self.mod_of(a.node.span(self.files)) != here)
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
                "duplicate type name `{label}` — already declared in module `{}` ({})",
                self.mods.key(home),
                self.mods.display(home)
            ),
            None => format!("duplicate type name `{label}`"),
        }
    }

    /// The visibility-fix hint for a decl in `def_mod` with `vis`,
    /// seen from `from`. The loud half of the crossing gate: each tier
    /// names what would widen it.
    pub(crate) fn vis_hint(&self, n: &str, from: ModuleId, def_mod: ModuleId, vis: Vis) -> String {
        match vis {
            Vis::Super => format!(
                "`{n}` is `pub(super)` — visible only in `{}`'s subtree, and `{}` is outside it",
                self.mods
                    .parent(def_mod)
                    .map(|p| self.mods.key(p))
                    .unwrap_or_default(),
                self.mods.key(from)
            ),
            _ => format!(
                "`{n}` is private to module `{}` — visible only inside it and its submodules; \
                 declare it `pub` (or `pub(pkg)`) to widen",
                self.mods.key(def_mod)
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
        decl_sp: ModuleFileSpan,
        name: &str,
        mvis: Option<Vis>,
    ) -> Option<String> {
        let def_mod = self.mod_of(decl_sp);
        let vis = mvis.unwrap_or(Vis::Self_);
        let from = self.cur_mod;
        if self.vis_crosses(from, def_mod, vis) {
            return None;
        }
        Some(format!(
            "`{owner}.{name}` — {}",
            self.vis_hint(name, from, def_mod, vis)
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
                // the field decls are the TYPE's file's nodes — read
                // through that file's tree, wherever this walk points
                let decl_ast = self.files.ast(d.node.file);
                let members: Vec<FieldRef> = match d.node.value {
                    ItemRef::Struct(h) => h.get(decl_ast).fields.clone(),
                    _ => Vec::new(),
                };
                let fvis = members
                    .iter()
                    .find_map(|&f| {
                        let FieldRef::Field(fh) = f else {
                            return None;
                        };
                        let fd = fh.get(decl_ast);
                        (fd.name.ident == name).then_some(fd.vis())
                    })
                    .flatten();
                let owner = d.name.text.as_ref();
                return self.member_vis_err(owner, d.node.span(self.files), label, fvis);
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
    /// binding ledger (`foreign_origins`, the mirror's `owner_of_data`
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
            .foreign_origins
            .get(&dname)
            .cloned()
            .unwrap_or_else(|| self.owner_of_data(dname));
        let owner = self
            .find_data(dname)
            .map(|d| d.name.text.to_string())
            .or_else(|| self.types.try_type_at(ty).map(|r| r.name.text.to_string()))
            .unwrap_or_default();
        Some(format!(
            "`{owner}.{label}` — {}",
            self.carried_vis_hint(label, origin.pkg(), fvis)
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
}

/// The manifest gate's one message, rendered from the row's capability
/// key — the use-line gate, the checker's qualified-head gate, and the
/// re-export gates (the leaf gates and the binding gates) all spell it.
pub(crate) fn gate_msg(key: &str) -> String {
    format!("`builtin::{key}` is not in scope — declare `builtin: {{ {key}: true }}` in rut.jsonc")
}
