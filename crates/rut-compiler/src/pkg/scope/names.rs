//! The name laws' hint doors: the miss diagnostics a resolution
//! names its fix with, answered from the scope's own tables — one
//! home, the resolvers ask. The binder kinds and the capability
//! gate's message ride beside them.

use rut_ast::*;
use rut_ir::types::{FieldVis, TyKind, TypeId};
use rut_ir::{sym, IdentId};

use super::PkgScope;
use crate::module_tree::ModuleId;
use crate::pkg::state::Types;
use crate::session::files::ModuleFileSpan;

impl<'a> PkgScope<'a> {
    /// The prelude's not-in-scope diagnostic: an import-gated prelude
    /// `pub` name names the fix exactly —
    /// `` `DisposalContext` is not in scope — `use builtin::{ DisposalContext }` ``.
    /// `None` when `n` is not one — the caller keeps its ordinary
    /// message (retired names are ordinary identifiers: they fall to
    /// the caller's plain unknown-name diagnostic). Every prelude name
    /// that can MISS is gated under the ambient-vocabulary law — the
    /// one ambient prelude name (`opaque`) resolves as a type head, so
    /// no ambient lane reaches this door.
    pub(crate) fn not_in_prelude_scope(&self, in_: ModuleId, n: rut_ast::Name) -> Option<String> {
        self.prelude_pubs.contains(&n.ident).then(|| {
            let name = self.spelling(in_, n);
            format!("`{name}` is not in scope — `use builtin::{{ {name} }}`")
        })
    }

    /// The `__builtin_*` namespace law: the compiler-internal words are
    /// spellable only inside the engine package. `Some(msg)` when the
    /// name is a `__builtin_*` spelling outside it — the caller puts it
    /// in place of its ordinary miss diagnostic (the keyword's own
    /// lowering and every name terminal check it the same way).
    pub(crate) fn builtin_spelling_err(
        &self,
        in_: ModuleId,
        name: rut_ast::Name,
    ) -> Option<String> {
        // the exemption follows the engine's own tree's identity (the
        // marker) — never the spec string
        if self.engine_builtin() {
            return None;
        }
        self.spelling(in_, name).starts_with("__builtin_").then(|| {
            "`__builtin_*` is a compiler builtin — only `builtin` may spell it".to_string()
        })
    }

    /// The keyword form (`__builtin_typeof`) has no source `Name`
    /// token in the tree; its fixed well-known id answers the same law.
    pub(crate) fn builtin_spelling_err_id(&self, n: IdentId) -> Option<String> {
        if self.engine_builtin() {
            return None;
        }
        (n == sym::BUILTIN_TYPEOF).then(|| {
            "`__builtin_*` is a compiler builtin — only `builtin` may spell it".to_string()
        })
    }

    /// The "declared elsewhere" hint for a bare name that missed the
    /// current module: name the module, and point at the `use` fix
    /// first (the law's spelling for a legal sibling name) with the
    /// qualified spelling as the alternative.
    pub(crate) fn elsewhere_hint(&self, in_: ModuleId, name: rut_ast::Name) -> Option<String> {
        let home = self.decl_home(name.ident)?;
        if home == in_ {
            return None;
        }
        let n = self.spelling(in_, name);
        if home == ModuleId::ROOT {
            // the ROOT module: the use head is the package's own name
            // (the only spelling that reaches the root — a scoped
            // package is the only place this hint can fire)
            let head = format!("`use {}::{{ {n} }}`", self.own_spec().pkg());
            return Some(format!(
                "`{n}` is declared in the root module ({}) — bind it with {head}",
                self.modules().display(home),
            ));
        }
        let home_key = self.modules().key(home);
        let q = home_key.replace('/', "::");
        Some(format!(
            "`{n}` is declared in module `{home_key}` ({}) — bind it with `use {q}::{{ {n} }}` (or qualify: `{q}::{n}`)",
            self.modules().display(home),
        ))
    }

    /// The "bound elsewhere" hint: the name rides another file's
    /// `use` — write the `use` in this file. An own-package binding
    /// says where the name comes from (imported there from module X).
    pub(crate) fn use_elsewhere_hint(&self, in_: ModuleId, name: rut_ast::Name) -> Option<String> {
        let sites = self.use_sites.get(&name.ident)?;
        let other = *sites.iter().find(|m| **m != in_)?;
        let where_ = if other == ModuleId::ROOT {
            "the root module".to_string()
        } else {
            format!("module `{}`", self.modules().key(other))
        };
        let note = match self
            .own_uses()
            .find(|(m, n, _)| *m == other && *n == name.ident)
            .map(|(_, _, t)| t)
        {
            Some(target) => format!(
                " (imported there from module `{}`)",
                self.modules().key(target)
            ),
            None => String::new(),
        };
        Some(format!(
            "`{}` is bound by a `use` in {}{} — write the `use` in this file",
            self.spelling(in_, name),
            where_,
            note
        ))
    }

    /// The "not bound" hint: the name IS a loaded dep's export, but
    /// no `use` statement of this compilation names it — the exact
    /// fix is writing one. `None` when the name is nobody's export
    /// (the caller keeps its plain unknown-name diagnostic).
    pub(crate) fn unbound_hint(&self, in_: ModuleId, name: rut_ast::Name) -> Option<String> {
        self.dep_exports().any(|k| k == name.ident).then(|| {
            format!(
                "`{}` is not bound — no `use` statement names it",
                self.spelling(in_, name)
            )
        })
    }

    /// Where does `name` live, if anywhere? The "declared elsewhere"
    /// hint's lookup: the first module whose tables declare it. `None`
    /// when the name is genuinely unknown (the caller keeps its plain
    /// unknown-name diagnostic).
    pub(crate) fn decl_home(&self, name: IdentId) -> Option<ModuleId> {
        if let Some((_, d)) = self.datas.iter().find(|(n, _)| *n == name) {
            return Some(self.mod_of(d.node.span(self.files())));
        }
        if let Some((_, d)) = self.enums.iter().find(|(n, _)| *n == name) {
            return Some(self.mod_of(d.node.span(self.files())));
        }
        if let Some((_, d)) = self.iface_decls.iter().find(|(n, _)| *n == name) {
            return Some(self.mod_of(d.node.span(self.files())));
        }
        if let Some(a) = self.aliases.iter().find(|a| a.name.id == name) {
            return Some(self.mod_of(a.node.span(self.files())));
        }
        if let Some((_, node)) = self.fn_nodes.iter().find(|(n, _)| n.id == name) {
            return Some(self.mod_of(node.span(self.files())));
        }
        if let Some((_, _, init, _)) = self.module_consts.iter().find(|(n, ..)| n.id == name) {
            return Some(self.mod_of(init.span(self.files())));
        }
        None
    }

    /// The type-table home (enum/data/iface/alias only) — the
    /// conservative cross-module duplicate message's lookup, and the
    /// qualified-leaf miss hint's "it lives in module X" clause.
    pub(crate) fn type_home(&self, name: IdentId) -> Option<ModuleId> {
        if let Some((_, d)) = self.datas.iter().find(|(n, _)| *n == name) {
            return Some(self.mod_of(d.node.span(self.files())));
        }
        if let Some((_, d)) = self.enums.iter().find(|(n, _)| *n == name) {
            return Some(self.mod_of(d.node.span(self.files())));
        }
        if let Some((_, d)) = self.iface_decls.iter().find(|(n, _)| *n == name) {
            return Some(self.mod_of(d.node.span(self.files())));
        }
        if let Some(a) = self.aliases.iter().find(|a| a.name.id == name) {
            return Some(self.mod_of(a.node.span(self.files())));
        }
        None
    }

    /// Is `name` declared as a TYPE (enum/data/iface/alias) in a module
    /// OTHER than the current one? The conservative cross-module
    /// duplicate gate's lookup: the type tables are NAME-keyed
    /// unit-wide (the `TypeTable` rows intern/dedup on the name), so
    /// two same-named
    /// type decls would share one row and one layout. The one-name law
    /// scopes to the file for everything else; THIS pair keeps the
    /// retired program-wide refusal until the type rows carry their
    /// module.
    pub(crate) fn type_declared_elsewhere(&self, in_: ModuleId, name: IdentId) -> bool {
        let here = in_;
        self.enums
            .iter()
            .any(|(n, d)| *n == name && self.mod_of(d.node.span(self.files())) != here)
            || self
                .datas
                .iter()
                .any(|(n, d)| *n == name && self.mod_of(d.node.span(self.files())) != here)
            || self
                .iface_decls
                .iter()
                .any(|(n, d)| *n == name && self.mod_of(d.node.span(self.files())) != here)
            || self
                .aliases
                .iter()
                .any(|a| a.name.id == name && self.mod_of(a.node.span(self.files())) != here)
    }

    /// The conservative cross-module type-duplicate message (the
    /// retired program-wide law's surviving half — see
    /// [`PkgScope::type_declared_elsewhere']); the caller fires it only for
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
                self.modules().key(home),
                self.modules().display(home)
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
                self.modules()
                    .parent(def_mod)
                    .map(|p| self.modules().key(p))
                    .unwrap_or_default(),
                self.modules().key(from)
            ),
            _ => format!(
                "`{n}` is private to module `{}` — visible only inside it and its submodules; \
                 declare it `pub` (or `pub(pkg)`) to widen",
                self.modules().key(def_mod)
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
        in_: ModuleId,
        owner: &str,
        decl_sp: ModuleFileSpan,
        name: &str,
        mvis: Option<Vis>,
    ) -> Option<String> {
        let def_mod = self.mod_of(decl_sp);
        let vis = mvis.unwrap_or(Vis::Self_);
        let from = in_;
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
    pub(crate) fn field_vis_err(
        &self,
        in_: ModuleId,
        types: &Types,
        ty: TypeId,
        name: IdentId,
        label: &str,
    ) -> Option<String> {
        let dname = types
            .inst_data()
            .get(&ty)
            .map(|(d, _)| *d)
            .or_else(|| self.datas.iter().find(|(_, d)| d.ty == ty).map(|(n, _)| *n));
        if let Some(dname) = dname {
            if let Some(d) = self.find_data(dname).cloned() {
                // the field decls are the TYPE's file's nodes — read
                // through that file's tree, wherever this walk points
                let decl_ast = self.files().ast(d.node.file);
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
                return self.member_vis_err(in_, owner, d.node.span(self.files()), label, fvis);
            }
            // `inst_data` names a FOREIGN decl (a mirror instantiation):
            // no body in this unit — the carried dial answers below
        }
        self.carried_field_vis_err(types, ty, name, label)
    }

    /// THE CONST FIELD LAW's write gate — `None` = writable. One source:
    /// the field row (stamped from the declaring AST at collection,
    /// carried on the wire for foreign rows). Constness is absolute,
    /// never module-relative: no AST half, no origin ledger.
    pub(crate) fn field_write_err(
        &self,
        types: &Types,
        ty: TypeId,
        name: IdentId,
    ) -> Option<String> {
        let TyKind::Struct { fields } = types.table().kind(ty) else {
            return None;
        };
        let f = fields.iter().find(|f| f.name.id == name)?;
        f.is_const.then(|| {
            format!(
                "cannot reassign `{}.{}` — a `const` field is not reassignable",
                types.name(ty),
                f.name.text
            )
        })
    }

    /// The field gate's carried half: `ty`'s row answers from the
    /// descriptor its exports carry (see [`PkgScope::field_vis_err']). A field
    /// this unit never declared takes the declaring package from the
    /// binding ledger (`foreign_origins`, the mirror's `owner_of_data`
    /// fallback). `None` = visible.
    pub(crate) fn carried_field_vis_err(
        &self,
        types: &Types,
        ty: TypeId,
        name: IdentId,
        label: &str,
    ) -> Option<String> {
        let TyKind::Struct { fields } = types.table().kind(ty) else {
            return None;
        };
        let fvis = fields.iter().find(|f| f.name.id == name)?.vis;
        if fvis == FieldVis::Pub {
            return None;
        }
        let dname = types
            .inst_data()
            .get(&ty)
            .map(|(d, _)| *d)
            .unwrap_or_else(|| types.table().type_at(ty).name.id);
        // the origin ledger spells the package key (`name@hash` in the
        // linked flows); the diagnostic names the package
        let origin = self
            .foreign_origins
            .get(&dname)
            .cloned()
            .unwrap_or_else(|| self.owner_of_data(dname));
        let owner = self
            .find_data(dname)
            .map(|d| d.name.text.to_string())
            .or_else(|| {
                types
                    .table()
                    .try_type_at(ty)
                    .map(|r| r.name.text.to_string())
            })
            .unwrap_or_default();
        Some(format!(
            "`{owner}.{label}` — {}",
            self.carried_vis_hint(label, origin.pkg(), fvis)
        ))
    }

    /// The crossing-fix hint for a CARRIED field's dial: each tier
    /// names the dial, the package that holds it, and the one widening
    /// that crosses — `pub` (the [`PkgScope::vis_hint'] conventions, the
    /// package speaking where a module would).
    pub(crate) fn carried_vis_hint(&self, n: &str, origin: &str, vis: FieldVis) -> String {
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

/// The manifest gate's one message, rendered from the row's capability
/// key — the use-line gate, the checker's qualified-head gate, and the
/// re-export gates (the leaf gates and the binding gates) all spell it.
pub(crate) fn gate_msg(key: &str) -> String {
    format!("`builtin::{key}` is not in scope — declare `builtin: {{ {key}: true }}` in rut.jsonc")
}
