//! The qualified/annotation tiers — the type tier at an annotation
//! boundary, the `::` member lists whose head is a type, and the
//! position-path tier (the intra-package walk + the dep-module lane).

use rut_compiler::ModuleId;

use super::rows::{push_item, CompletionOut};
use super::CompletionKind;
use crate::resolve::mods::PkgTree;
use crate::resolve::{self, FileScope};
use crate::world::ty::TyForm;
use crate::world::{FileId, World};

// ---- the qualified-position tier (intra-package) ----

/// The type tier at an annotation boundary — `let x: ⏐`, `id: u⏐`,
/// `fn f() -> ⏐`: the parser's primitive table (the ONE
/// `PRIMITIVE_TYS` — enumerated, never a duplicated list), the open
/// document's own types, the world's AMBIENT primitive rows, and the
/// foreign types the document already `use`s. Keywords, fns, and
/// locals stay off: values never ride a type position. The caller
/// merges the auto-import tier's TYPE rows behind these — a foreign
/// pub type matching the prefix rides with the same `use mod::Name;`
/// insert ([`super::auto_import::ImportSlot::Type`]).
pub(super) fn type_tier_completions(w: &World, file: FileId) -> Vec<CompletionOut> {
    let mut out: Vec<CompletionOut> = Vec::new();
    for p in crate::doc::PRIMITIVE_TYS {
        push_item(
            &mut out,
            CompletionOut::plain(
                (*p).to_string(),
                "primitive".to_string(),
                Vec::new(),
                CompletionKind::Type,
            ),
        );
    }
    // the names the document's use edges bind — the file scope's own
    // resolve (the bare tier's imported gate, one home)
    let bound: FileScope = resolve::use_bound_scope(w, file);
    for id in w.chain(file) {
        let f = w.file(id);
        let own = id == file;
        for t in f.types() {
            // the same bare gate the decl tiers read: own types always,
            // foreign types when ambient or bound by a use edge
            if !own && !t.ambient() && !resolve::bound_has(&bound, f, t.ident()) {
                continue;
            }
            push_item(
                &mut out,
                CompletionOut::plain(
                    t.name().to_string(),
                    t.head(),
                    t.doc_lines(),
                    match t.form() {
                        TyForm::Interface => CompletionKind::Interface,
                        _ => CompletionKind::Type,
                    },
                ),
            );
        }
    }
    out.sort_by(|a, b| a.label.cmp(&b.label));
    out
}

/// Member completions after `<TypeHead>::` — the `::` law's member
/// lists whose head is a type, reusing the index lookup hover's member
/// lane keys on (`type_decl` — the file scope's first type): an enum
/// head offers its members, any
/// other type head its statics and associated fns (the body rows —
/// the owner string IS the type's name). An
/// interface head offers nothing: its signatures ride receivers,
/// never `::`. The member-vis gate rides the site context `doc` (the
/// same dial the receiver tier applies — enum variants exempt, struct
/// statics + associated fns gate). `None` = the head resolves to no
/// indexed type (the caller falls through); a resolved head is FINAL
/// — the filtered list is the answer even when empty (the known-head
/// law, like the module tier's).
pub(super) fn type_head_completions(
    w: &World,
    file: FileId,
    segs: &[rut_ast::Name],
) -> Option<Vec<CompletionOut>> {
    let (head, rest) = segs.split_first()?;
    let ty = resolve::type_decl(w, file, head.ident)?;
    let mut out: Vec<CompletionOut> = Vec::new();
    // a deeper walk under a type head descends nothing — types are not
    // namespaces (`Color::Red::` answers empty, final)
    if rest.is_empty() {
        match ty.form() {
            // `Color::⏐` — the declared members (the enum lane's rows
            // — the variants never gate)
            TyForm::Enum => {
                for m in ty.fields() {
                    push_item(
                        &mut out,
                        CompletionOut::plain(
                            m.name().to_string(),
                            m.src(),
                            m.doc_lines(),
                            CompletionKind::EnumMember,
                        ),
                    );
                }
            }
            // `Greeter::⏐` — interface members ride receivers
            TyForm::Interface => {}
            // `Counter::⏐` — statics first, then the associated fns,
            // each row through the member-vis dial (struct statics and
            // fields gate; the primitive surfaces are compiler-lowered)
            _ => {
                let record = ty.form() == TyForm::Struct;
                // a primitive's type-methods (`str::join`,
                // `str::from_code`) ride the `::` tier
                if ty.form() == TyForm::Primitive {
                    for m in ty.methods() {
                        if m.takes_self() {
                            continue;
                        }
                        push_item(
                            &mut out,
                            CompletionOut::plain(
                                m.name().to_string(),
                                m.src(),
                                m.doc_lines(),
                                CompletionKind::Method,
                            ),
                        );
                    }
                }
                for m in ty.fields() {
                    // a declared static — the verdict rides the node's
                    // own modifier chain, never a string match on the
                    // rendered slice
                    if m.is_static() {
                        if record && !resolve::member_dial_allows(w, file, m.file, m.vis()) {
                            continue;
                        }
                        push_item(
                            &mut out,
                            CompletionOut::plain(
                                m.name().to_string(),
                                m.src(),
                                m.doc_lines(),
                                CompletionKind::Field,
                            ),
                        );
                    }
                }
                for id in w.chain(file) {
                    for fv in w.file(id).fns() {
                        if fv.owner_ident() != Some(head.ident)
                            || !resolve::member_dial_allows(w, file, fv.file, fv.vis())
                        {
                            continue;
                        }
                        push_item(
                            &mut out,
                            CompletionOut::plain(
                                fv.name().to_string(),
                                fv.src(),
                                fv.doc_lines(),
                                CompletionKind::Fn,
                            ),
                        );
                    }
                }
            }
        }
    }
    out.sort_by(|a, b| a.label.cmp(&b.label));
    Some(out)
}

/// A use of the DOC that bound `head` as a member of a NAMED dep
/// (`use calc::{ math }`): answers the dep's package tree and the
/// walked module node. The dep must be a mounted, named index; a use
/// that bound a plain name answers nothing here.
fn use_bound_dep_module<'a>(
    w: &'a World,
    file: FileId,
    head: &rut_ast::Name,
) -> Option<(PkgTree<'a>, ModuleId)> {
    let doc_file = w.file(file);
    for u in doc_file.uses() {
        if u.ident() != head.ident || u.path().is_empty() {
            continue;
        }
        let pkg = u.pkg();
        // the dep must be mounted and named (a named file answers for it)
        if !w
            .chain(file)
            .any(|id| w.file(id).stamp.module.as_deref() == Some(pkg))
        {
            continue;
        }
        // the walked module: a flat use's leaf IS the module
        // (`use calc::{ math }` → `math`); a qualified use's deeper
        // segments walk the dep's tree
        let tree = PkgTree::of(w, Some(pkg), file);
        let segs_owned: Vec<String> = if u.path().len() == 1 {
            vec![u.name().to_string()]
        } else {
            u.path()[1..].to_vec()
        };
        let segs: Vec<&str> = segs_owned.iter().map(String::as_str).collect();
        let Some(m) = tree.walk(tree.root(), &segs) else {
            continue;
        };
        // the binding must land on a MODULE of the dep (a fn/const
        // leaf heads no path)
        if tree.file_of(m).is_none() {
            continue;
        }
        return Some((tree, m));
    }
    None
}

/// Position-path completions: after `modname::` in a package's own
/// file, the resolved module's members VISIBLE to the current file —
/// the phase-3 tier predicate (`private` reaches the declaring module
/// and descendants, `pub(super)` the parent's subtree, `pub(pkg)` the
/// whole package, `pub` everywhere) applied to every row. Declared
/// children of any edge vis ride as walkable segments (the
/// intra-package walk gates leaves, not heads). The dep-module lane
/// rides beside the own-package one: a use of this doc that bound a
/// module of a named dep (`use calc::{ math }`) heads the path into
/// the DEP's tree — the editor's mirror of the engine's
/// `math::sqrt(x)` / `math::PI` resolution. `None` = the head did not
/// resolve to a module (the caller falls through).
pub(super) fn position_path_completions(
    w: &World,
    file: FileId,
    segs: &[rut_ast::Name],
) -> Option<Vec<CompletionOut>> {
    let (head, rest) = segs.split_first()?;
    let doc_file = w.file(file);
    let head_text = doc_file.doc.text(head.span);
    let own = PkgTree::of(w, doc_file.stamp.module.as_deref(), file);
    let (tree, start) = match own.head(file, head_text) {
        Some(m) => (own, m),
        None => use_bound_dep_module(w, file, head)?,
    };
    // the interior walk's texts — the segments' own spans on the
    // queried document
    let rest_texts: Vec<String> = rest
        .iter()
        .map(|s| doc_file.doc.text(s.span).to_string())
        .collect();
    let rest_segs: Vec<&str> = rest_texts.iter().map(String::as_str).collect();
    let walked = tree.walk(start, &rest_segs)?;
    let scope = if tree.module_of(file) == Some(walked) {
        Some(file)
    } else {
        tree.file_of(walked)
    };
    let Some(scope) = scope else {
        return Some(Vec::new());
    };
    let from = tree.module_of(file).unwrap_or_else(|| tree.root());
    let scope_file = w.file(scope);
    let mut out: Vec<CompletionOut> = Vec::new();
    // the walkable children — any declared edge (intra-package)
    for m in scope_file.mods() {
        let Some((child, _)) = tree.tree().child(walked, m.name()) else {
            continue;
        };
        push_item(
            &mut out,
            CompletionOut::plain(
                m.name().to_string(),
                format!("file module — {}", tree.display(child)),
                m.doc_lines(),
                CompletionKind::Module,
            ),
        );
    }
    for t in scope_file.types() {
        if !tree.vis_crosses(from, walked, t.vis()) {
            continue;
        }
        push_item(
            &mut out,
            CompletionOut::plain(
                t.name().to_string(),
                t.head(),
                t.doc_lines(),
                match t.form() {
                    TyForm::Interface => CompletionKind::Interface,
                    _ => CompletionKind::Type,
                },
            ),
        );
    }
    for f in scope_file.fns() {
        if f.owner().is_some() || !tree.vis_crosses(from, walked, f.vis()) {
            continue;
        }
        push_item(
            &mut out,
            CompletionOut::plain(
                f.name().to_string(),
                f.src(),
                f.doc_lines(),
                CompletionKind::Fn,
            ),
        );
    }
    for l in scope_file.consts() {
        if !tree.vis_crosses(from, walked, l.vis()) {
            continue;
        }
        push_item(
            &mut out,
            CompletionOut::plain(
                l.name().to_string(),
                l.src(),
                l.doc_lines(),
                CompletionKind::Const,
            ),
        );
    }
    // a `pub use` re-export: the imported name joined the module's
    // surface — the same tier the use-path exports ride, gated by the
    // use's declared vis (the engine's leaf gate reads the same row).
    for u in scope_file.uses() {
        if !tree.vis_crosses(from, walked, u.vis()) {
            continue;
        }
        let src = u.path().join("::");
        push_item(
            &mut out,
            CompletionOut::plain(
                u.name().to_string(),
                format!("re-export of {src}::{}", u.name()),
                Vec::new(),
                if crate::doc::is_cap(u.name()) {
                    CompletionKind::Type
                } else {
                    CompletionKind::Fn
                },
            ),
        );
    }
    out.sort_by(|a, b| a.label.cmp(&b.label));
    Some(out)
}
