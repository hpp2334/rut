//! The name laws' hint doors: the miss diagnostics a resolution
//! names its fix with, answered from the scope's own tables — one
//! home, the resolvers ask. The binder kinds and the capability
//! gate's message ride beside them.

use crate::pkg::Compile;
use crate::vocab::types::{FieldVis, TyKind, TypeId};
use rut_ast::sym;
use rut_ast::IdentId;
use rut_ast::*;

use super::PkgScope;
use crate::keyed::DeclSpec;
use crate::module_tree::ModuleId;
use crate::session::files::ModuleFileSpan;

impl<'a> PkgScope<'a> {
    /// The prelude's not-in-scope diagnostic (S1): an import-gated
    /// prelude name names the fix exactly —
    /// `` `DisposalContext` is not in scope — `import { DisposalContext } from "builtin"` ``.
    /// `None` when `n` is not one — the caller keeps its ordinary
    /// message (retired names are ordinary identifiers: they fall to
    /// the caller's plain unknown-name diagnostic). Every prelude name
    /// that can MISS is gated under the ambient-vocabulary law — the
    /// one ambient prelude name (`opaque`) resolves as a type head, so
    /// no ambient lane reaches this door.
    pub(crate) fn not_in_prelude_scope(&self, in_: ModuleId, n: rut_ast::Name) -> Option<String> {
        self.prelude_pubs.contains(&n.ident).then(|| {
            let name = self.spelling(in_, n);
            if self.already_bound_in(in_, n.ident) {
                return format!(
                    "`{name}` is already bound in `{}`",
                    self.modules().module_path(in_)
                );
            }
            format!("`{name}` is not in scope — `import {{ {name} }} from \"builtin\"`")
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

    /// Is `name` already bound (a declaration or an import leaf) in
    /// `in_`'s file? A hint never suggests importing a spelling the file
    /// already owns.
    fn already_bound_in(&self, in_: ModuleId, name: IdentId) -> bool {
        self.one_name_has((in_, name)) || self.own_binding(in_, name).is_some()
    }

    /// The honest fix text for a bare name declared in `home` but read in
    /// `in_`: an import line only when the target actually exports it and
    /// the current file does not already bind the spelling; otherwise the
    /// reason the import would not work.
    pub(crate) fn import_fix(&self, in_: ModuleId, home: ModuleId, name: rut_ast::Name) -> String {
        let n = self.spelling(in_, name);
        if self.already_bound_in(in_, name.ident) {
            return format!(
                "`{n}` is already bound in `{}`",
                self.modules().module_path(in_)
            );
        }
        match self.decl_vis(home, name.ident) {
            Some(vis) if self.vis_crosses(in_, home, vis) => {
                let spec = match self.modules().name(home).is_empty() {
                    true => "@".to_string(),
                    false => format!("@/{}", self.modules().name(home)),
                };
                format!("import it: `import {{ {n} }} from \"{spec}\"`")
            }
            Some(_) => format!(
                "`{n}` is private to `{}` — mark it `export`/`export(pkg)` there",
                self.modules().module_path(home)
            ),
            None => format!(
                "`{n}` is not exported by `{}`",
                self.modules().module_path(home)
            ),
        }
    }

    /// The declared item's visibility in `home` (off its own AST node).
    fn decl_vis(&self, home: ModuleId, name: IdentId) -> Option<Vis> {
        let item = self.pkg().decl_named(home, name)?;
        let ast = self.files().ast(home);
        match item.value {
            ItemRef::Import(h) => Some(h.get(ast).vis()),
            ItemRef::Alias(h) => Some(h.get(ast).vis()),
            ItemRef::ModuleConst(h) => Some(h.get(ast).vis()),
            ItemRef::Enum(h) => Some(h.get(ast).vis()),
            ItemRef::Struct(h) => Some(h.get(ast).vis()),
            ItemRef::Interface(h) => Some(h.get(ast).vis()),
            ItemRef::Fn(h) => Some(h.get(ast).vis()),
            _ => None,
        }
    }

    /// The "declared elsewhere" hint (S2) for a bare name that missed
    /// the current file: name the file that declares it, and spell the
    /// verified fix (an import line only when the target exports it and
    /// the file does not already bind it).
    pub(crate) fn elsewhere_hint(&self, in_: ModuleId, name: rut_ast::Name) -> Option<String> {
        let home = self.decl_home(name.ident)?;
        if home == in_ {
            return None;
        }
        let n = self.spelling(in_, name);
        let fix = self.import_fix(in_, home, name);
        Some(format!(
            "`{n}` is declared in `{}` — {fix}",
            self.modules().module_path(home),
        ))
    }

    /// The "bound elsewhere" hint (S3): the name rides another file's
    /// `import` — write the `import` in this file. An own-package
    /// binding says where the name comes from (the edge's specifier).
    pub(crate) fn use_elsewhere_hint(&self, in_: ModuleId, name: rut_ast::Name) -> Option<String> {
        let sites = self.import_sites.get(&name.ident)?;
        // A same-file-only import site is a live binding, not a hint: return
        // `None` so probing callers fall through to the resolution lane that
        // owns the name (e.g. a namespace import's qualified value path).
        let other = *sites.iter().find(|m| **m != in_)?;
        if self.already_bound_in(in_, name.ident) {
            return Some(format!(
                "`{}` is already bound in `{}`",
                self.spelling(in_, name),
                self.modules().module_path(in_)
            ));
        }
        let where_ = if other == ModuleId(0) {
            "the root file".to_string()
        } else {
            format!("`{}`", self.modules().module_path(other))
        };
        let note = self
            .import_index()
            .source_leaves()
            .find(|b| {
                b.file == other
                    && b.name(self.files()).ident == name.ident
                    && matches!(b.target, crate::pkg::ImportTarget::Own { .. })
            })
            .map(|b| {
                format!(
                    " (imported there from `{}`)",
                    b.node.get(self.files()).spec.text
                )
            })
            .unwrap_or_default();
        Some(format!(
            "`{}` is bound by an `import` in {}{} — write the `import` in this file",
            self.spelling(in_, name),
            where_,
            note
        ))
    }

    /// The "not bound" hint (S4): the name IS a loaded dep's export,
    /// but no `import` of this compilation names it — the exact fix is
    /// writing one. `None` when the name is nobody's export (the
    /// caller keeps its plain unknown-name diagnostic).
    pub(crate) fn unbound_hint(
        &self,
        in_: ModuleId,
        name: rut_ast::Name,
        inputs: &crate::pkg::CompileInputs,
    ) -> Option<String> {
        let n = self.spelling(in_, name);
        if self.already_bound_in(in_, name.ident) {
            return Some(format!(
                "`{n}` is already bound in `{}`",
                self.modules().module_path(in_)
            ));
        }
        if !inputs.dep_exports_named(name.ident).is_empty() {
            return Some(format!("`{n}` is not bound — no `import` names it"));
        }
        // A dependency's private declaration is not importable: name the
        // reason and the widening rather than suggesting an import line.
        for d in inputs.deps.iter().chain(inputs.closure.iter()) {
            let data = &d.data;
            let Some(decl) = data.decls.iter().find(|de| de.name.text.as_ref() == n) else {
                continue;
            };
            let spec = d.pkg.pkg();
            if decl.key.module == ModuleId(0) {
                return Some(format!(
                    "`{n}` is not exported by `{spec}` — mark it `export` there"
                ));
            }
            let file = data.module_path(decl.key.module);
            return Some(format!(
                "`{n}` is not exported by `{spec}` — it is declared in `{spec}`'s `{file}` but `{spec}`'s `index.rut` does not re-export it"
            ));
        }
        None
    }

    /// Where does `name` live, if anywhere? The "declared elsewhere"
    /// hint's lookup: the first module whose tables declare it. `None`
    /// when the name is genuinely unknown (the caller keeps its plain
    /// unknown-name diagnostic).
    pub(crate) fn decl_home(&self, name: IdentId) -> Option<ModuleId> {
        self.bindings
            .iter()
            .filter(|((_, n), _)| *n == name)
            .map(|((m, _), _)| *m)
            .min_by_key(|m| (m.0,))
    }

    /// The type-table home (enum/data/iface/alias only) — the
    /// conservative cross-module duplicate message's lookup, and the
    /// qualified-leaf miss hint's "it lives in module X" clause.
    pub(crate) fn type_home(&self, name: IdentId) -> Option<ModuleId> {
        self.bindings
            .iter()
            .filter(|((_, n), b)| {
                *n == name
                    && matches!(
                        b.kind,
                        crate::pkg::scope::DeclKind::Struct
                            | crate::pkg::scope::DeclKind::Enum
                            | crate::pkg::scope::DeclKind::Interface
                            | crate::pkg::scope::DeclKind::Alias
                    )
            })
            .map(|((m, _), _)| *m)
            .min_by_key(|m| (m.0,))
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
        self.bindings.iter().any(|((m, n), b)| {
            *n == name
                && *m != here
                && matches!(
                    b.kind,
                    crate::pkg::scope::DeclKind::Struct
                        | crate::pkg::scope::DeclKind::Enum
                        | crate::pkg::scope::DeclKind::Interface
                        | crate::pkg::scope::DeclKind::Alias
                )
        })
    }

    /// The conservative cross-module type-duplicate message (the
    /// retired program-wide law's surviving half — see
    /// [`PkgScope::type_declared_elsewhere']); the caller fires it only for
    /// a decl in another module, so the home is always present.
    pub(crate) fn dup_type_msg(&self, name: IdentId) -> String {
        let label = self
            .bindings
            .iter()
            .find(|((_, n), b)| {
                *n == name
                    && matches!(
                        b.kind,
                        crate::pkg::scope::DeclKind::Struct
                            | crate::pkg::scope::DeclKind::Enum
                            | crate::pkg::scope::DeclKind::Interface
                            | crate::pkg::scope::DeclKind::Alias
                    )
            })
            .map(|(_, b)| b.name.text.clone())
            .unwrap_or_default();
        format!("duplicate type `{label}` — a type name is unit-wide in this build")
    }

    /// The visibility-fix hint (S6) for a decl in `def_mod` with
    /// `vis`, seen from `from`. The loud half of the crossing gate:
    /// each tier names what would widen it. (The gate only ever asks
    /// for a refused tier — `public` and `public(pkg)` cross within
    /// the package by construction, so the `Self_` sentence is the
    /// reachable one.)
    pub(crate) fn vis_hint(&self, n: &str, _from: ModuleId, def_mod: ModuleId, vis: Vis) -> String {
        match vis {
            Vis::Pub | Vis::Pkg => format!(
                "`{n}` is `public(pkg)` — visible only inside its package; declare it `public` to widen"
            ),
            Vis::Self_ => format!(
                "`{n}` is private to `{}` — visible only inside it; declare it `public` (or `public(pkg)`) to widen",
                self.modules().module_path(def_mod)
            ),
        }
    }

    /// The member-visibility law (struct members and body methods take
    /// the `public` dial — `public` members cross files, a plain
    /// unannotated member is file-private): may the CURRENT
    /// file see `owner`'s member, whose declaration stands at
    /// `decl_node` with `mvis` (`None` = the file-private default)?
    /// `None` = visible; `Some` spells the crossing fix — the
    /// free-function wording family, the owner prefixed. Struct FIELDS use the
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

    /// The crossing-fix hint for a CARRIED field's dial: each tier
    /// names the dial, the package that holds it, and the one widening
    /// that crosses — `public` (the [`PkgScope::vis_hint'] conventions,
    /// the package speaking where a file would).
    pub(crate) fn carried_vis_hint(&self, n: &str, origin: &str, vis: FieldVis) -> String {
        match vis {
            FieldVis::Private => format!(
                "`{n}` is private to package `{origin}` — declare it `public` to cross"
            ),
            FieldVis::Pkg => format!(
                "`{n}` is `public(pkg)` — visible only inside package `{origin}`; declare it `public` to cross"
            ),
            // the gate refuses only non-Pub dials; Pub never reaches here
            FieldVis::Pub => String::new(),
        }
    }
}

/// One one-name registry row: the binding kind, the item's span, and
/// the citation text when the binder is an `import` leaf (its
/// specifier — the duplicate diagnostic renders it).
pub(crate) type OneNameRow = (NameKind, ModuleFileSpan, Option<Box<str>>);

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
    Import,
}

impl NameKind {
    /// The citation word in the decl-shape duplicate message.
    pub(crate) fn word(self) -> &'static str {
        match self {
            NameKind::Struct => "struct",
            NameKind::Enum => "enum",
            NameKind::Interface => "interface",
            NameKind::Alias => "alias",
            NameKind::Fn => "function",
            NameKind::ModuleConst => "module const",
            NameKind::Import => "import",
        }
    }
}

/// The manifest gate's one message (plan S5), rendered from the row's
/// capability key — the import-line gate, the checker's qualified-head
/// gate, and the re-export gates (the leaf gates and the binding gates)
/// all spell it.
pub(crate) fn gate_msg(key: &str) -> String {
    format!("`builtin`'s `{key}` is gated — declare `builtin: {{ {key}: true }}` in rut.jsonc")
}

impl Compile<'_> {
    /// The field gate's carried half: `ty`'s row answers from the
    /// descriptor its exports carry (see [`PkgScope::field_vis_err']). A field
    /// this unit never declared takes the declaring package from the
    /// binding ledger (`foreign_origins`, the mirror's `owner_of_data`
    /// fallback). `None` = visible.
    pub(crate) fn carried_field_vis_err(
        &self,
        ty: TypeId,
        name: IdentId,
        label: &str,
    ) -> Option<String> {
        let TyKind::Struct { fields } = self.types.table().kind(ty) else {
            return None;
        };
        let fvis = fields.iter().find(|f| f.name.id == name)?.vis;
        if fvis == FieldVis::Pub {
            return None;
        }
        let dname = self
            .types
            .inst_data()
            .get(&ty)
            .map(|(d, _)| *d)
            .unwrap_or_else(|| self.types.table().type_at(ty).name.id);
        // the origin ledger spells the package key (`name@hash` in the
        // linked flows); the diagnostic names the package
        let origin = self
            .scope
            .foreign_origins
            .get(&dname)
            .cloned()
            .unwrap_or_else(|| self.scope.owner_of_data(dname));
        let owner = self
            .build
            .find_data(&self.scope, dname)
            .map(|d| d.name.text.to_string())
            .or_else(|| {
                self.types
                    .table()
                    .try_type_at(ty)
                    .map(|_| self.ty_name(ty).text.to_string())
            })
            .unwrap_or_default();
        Some(format!(
            "`{owner}.{label}` — {}",
            self.scope.carried_vis_hint(label, origin.pkg(), fvis)
        ))
    }

    /// The member gate's carried half: a used foreign struct's inherent
    /// method row carries its declared dial; every dial except `Pub`
    /// refuses across the package door, naming the declaring package.
    /// `None` = visible.
    pub(crate) fn carried_member_vis_err(
        &self,
        ih: usize,
        midx: usize,
        owner_label: &str,
    ) -> Option<String> {
        let row = self.scope.foreign_inherents().get(ih)?;
        let m = row.methods.get(midx)?;
        if m.vis == FieldVis::Pub {
            return None;
        }
        let origin = if let Some(key) = &row.owner {
            key.pkg.pkg().to_string()
        } else if let Some(key) = row.method_keys.get(midx).and_then(|k| k.as_ref()) {
            key.pkg.pkg().to_string()
        } else {
            let dname = self
                .types
                .inst_data()
                .get(&row.target)
                .map(|(d, _)| *d)
                .or_else(|| {
                    self.types
                        .table()
                        .try_type_at(row.target)
                        .map(|t| t.name.id)
                });
            match dname {
                Some(d) => self
                    .scope
                    .foreign_origins
                    .get(&d)
                    .cloned()
                    .unwrap_or_else(|| self.scope.owner_of_data(d))
                    .pkg()
                    .to_string(),
                None => self.scope.own_spec().pkg().to_string(),
            }
        };
        let mtext = m.name.text.to_string();
        let label = if owner_label.is_empty() {
            row.owner
                .as_ref()
                .and_then(|k| {
                    self.inputs
                        .data(&k.pkg)
                        .and_then(|d| d.decl(k))
                        .map(|e| e.name.text.to_string())
                })
                .unwrap_or_default()
        } else {
            owner_label.to_string()
        };
        Some(format!(
            "`{label}.{mtext}` — {}",
            self.scope.carried_vis_hint(&mtext, &origin, m.vis)
        ))
    }

    /// THE CONST FIELD LAW's write gate — `None` = writable. One source:
    /// the field row (stamped from the declaring AST at collection,
    /// carried on the wire for foreign rows). Constness is absolute,
    /// never module-relative: no AST half, no origin ledger.
    pub(crate) fn field_write_err(&self, ty: TypeId, name: IdentId) -> Option<String> {
        let TyKind::Struct { fields } = self.types.table().kind(ty) else {
            return None;
        };
        let f = fields.iter().find(|f| f.name.id == name)?;
        f.is_const.then(|| {
            format!(
                "cannot reassign `{}.{}` — a `const` field is not reassignable",
                self.ty_name(ty).text,
                f.name.text
            )
        })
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
        ty: TypeId,
        name: IdentId,
        label: &str,
    ) -> Option<String> {
        let dname = self
            .types
            .inst_data()
            .get(&ty)
            .map(|(d, _)| *d)
            .or_else(|| {
                self.build
                    .decls()
                    .iter()
                    .find(|d| {
                        matches!(&d.kind, DeclSpec::Struct { .. }) && self.types.decl_ty(d) == ty
                    })
                    .map(|d| d.name.id)
            });
        if let Some(dname) = dname {
            if let Some(d) = self.build.find_data(&self.scope, dname) {
                let decl_ast = self.scope.files().ast(d.key.module);
                let members: Vec<FieldRef> = {
                    let any = rut_ast::AnyHandle {
                        kind: d.key.node.kind,
                        idx: d.key.node.idx,
                    };
                    any.downcast::<rut_ast::StructNode>()
                        .map(|h| h.get(decl_ast).fields.clone())
                        .unwrap_or_default()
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
                let sp = {
                    let any = rut_ast::AnyHandle {
                        kind: d.key.node.kind,
                        idx: d.key.node.idx,
                    };
                    self.scope.at_any(d.key.module, any)
                };
                return self.scope.member_vis_err(in_, owner, sp, label, fvis);
            }
        }
        self.carried_field_vis_err(ty, name, label)
    }
}
