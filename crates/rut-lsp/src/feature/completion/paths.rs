//! The qualified/annotation tiers — the type tier at an annotation
//! boundary, the `::` member lists whose head is a type, and the
//! position-path tier (the namespace walk + the dep-namespace lane).

use rut_ast::parser::SpecKind;
use rut_compiler::ModuleId;

use super::rows::{push_item, CompletionOut};
use super::CompletionKind;
use crate::resolve::mods::PkgTree;
use crate::resolve::{self, FileScope};
use crate::world::ty::TyForm;
use crate::world::{FileId, World};

// ---- the qualified-position tier (intra-package) ----

/// The type tier at an annotation boundary — `let x: ⏐`, `id: u⏐`,
/// `function f() -> ⏐`: the parser's primitive table (the ONE
/// `PRIMITIVE_TYS` — enumerated, never a duplicated list), the open
/// document's own types, the world's AMBIENT primitive rows, and the
/// foreign types the document already imports. Keywords, fns, and
/// locals stay off: values never ride a type position. The caller
/// merges the auto-import tier's TYPE rows behind these — a foreign
/// public type matching the prefix rides with the same
/// `import { Name } from "…";` insert ([`super::auto_import::ImportSlot::Type`]).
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
    // the names the document's import edges bind — the file scope's own
    // resolve (the bare tier's imported gate, one home)
    let bound: FileScope = resolve::import_bound_scope(w, file);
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
                // a primitive's type-methods (`string::join`,
                // `string::from_code`) ride the `::` tier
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

/// A namespace binding of the DOC that heads into a NAMED dep
/// (`import * as calc from "calc"`): answers the dep's package tree
/// and its root row. The dep must be a mounted, named index; a
/// plain-name import answers nothing here.
fn dep_namespace_module<'a>(
    w: &'a World,
    file: FileId,
    head: &rut_ast::Name,
) -> Option<(PkgTree<'a>, ModuleId)> {
    let doc_file = w.file(file);
    for u in doc_file.imports() {
        if !u.is_namespace() || u.imported_ident() != head.ident {
            continue;
        }
        // bare specifier only — an own-package namespace rides the own
        // lane below
        if rut_ast::parser::spec_kind(u.spec()) != Ok(SpecKind::Bare) {
            continue;
        }
        let pkg = u.spec();
        // the dep must be mounted and named (a named file answers for it)
        if !w
            .chain(file)
            .any(|id| w.file(id).stamp.package.as_deref() == Some(pkg))
        {
            continue;
        }
        let tree = PkgTree::of(w, Some(pkg), file);
        let m = tree.root();
        // the binding must land on a MODULE of the dep (a fn/const
        // leaf heads no path)
        if tree.file_of(m).is_none() {
            continue;
        }
        return Some((tree, m));
    }
    None
}

/// Position-path completions: after `namespace::` in a package's own
/// file, the landed module's members VISIBLE to the current file —
/// the tree's crossing law applied to every row. Namespace children
/// of any row vis ride as walkable segments (the walk gates leaves,
/// not heads). The dep-namespace lane rides beside the own-package
/// one: a namespace import of the doc that names a mounted dep
/// (`import * as calc from "calc"`) heads the path into the DEP's
/// tree. `None` = the head did not
/// resolve to a module (the caller falls through).
pub(super) fn position_path_completions(
    w: &World,
    file: FileId,
    segs: &[rut_ast::Name],
) -> Option<Vec<CompletionOut>> {
    let (head, rest) = segs.split_first()?;
    let doc_file = w.file(file);
    // the head: an own namespace binding (the row's stem row) or a
    // dep namespace binding (the dep's barrel row)
    let (tree, start, cross) = match own_namespace_row(w, file, head) {
        Some((t, m)) => (t, m, false),
        None => {
            let (t, m) = dep_namespace_module(w, file, head)?;
            (t, m, true)
        }
    };
    // the interior walk's texts — the segments' own spans on the
    // queried document; each nests a namespace re-export row
    let mut walked = start;
    for s in rest {
        let seg_text = doc_file.doc.text(s.span).to_string();
        let (child, _) = tree.namespace_child(walked, &seg_text)?;
        walked = child;
    }
    let scope = if tree.module_of(file) == Some(walked) {
        Some(file)
    } else {
        tree.file_of(walked)
    };
    let Some(scope) = scope else {
        return Some(Vec::new());
    };
    let from = tree.module_of(file).unwrap_or_else(|| tree.root());
    // a cross-package head (a dep namespace) gates on `public` alone —
    // never the root sentinel's `Pkg` pass
    let passes = |vis: rut_ast::Vis| -> bool {
        if cross {
            vis == rut_ast::Vis::Pub
        } else {
            tree.vis_crosses(from, walked, vis)
        }
    };
    let scope_file = w.file(scope);
    let mut out: Vec<CompletionOut> = Vec::new();
    // the walkable namespace children — any exported namespace row
    for u in scope_file.imports() {
        if !u.is_namespace() || u.vis() == rut_ast::Vis::Self_ {
            continue;
        }
        if !passes(u.vis()) {
            continue;
        }
        if tree.namespace_child(walked, u.name()).is_none() {
            continue;
        }
        push_item(
            &mut out,
            CompletionOut::plain(
                u.name().to_string(),
                format!("namespace {} — {}", u.name(), u.spec()),
                Vec::new(),
                CompletionKind::Module,
            ),
        );
    }
    for t in scope_file.types() {
        if !passes(t.vis()) {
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
        if f.owner().is_some() || !passes(f.vis()) {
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
        if !passes(l.vis()) {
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
    // a re-export row: the imported name joined the module's
    // surface — the same tier the import-clause exports ride, gated by
    // the row's declared vis (the engine's leaf gate reads the same row).
    for u in scope_file.imports() {
        if u.is_namespace() || u.vis() == rut_ast::Vis::Self_ {
            continue;
        }
        if !passes(u.vis()) {
            continue;
        }
        push_item(
            &mut out,
            CompletionOut::plain(
                u.name().to_string(),
                format!("re-export of {}::{}", u.spec(), u.imported()),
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

/// the doc's own namespace binding that spells `head` — the row's
/// target module in the own tree (the stem the specifier resolves to)
fn own_namespace_row<'a>(
    w: &'a World,
    file: FileId,
    head: &rut_ast::Name,
) -> Option<(PkgTree<'a>, ModuleId)> {
    let doc_file = w.file(file);
    let tree = PkgTree::of(w, doc_file.stamp.package.as_deref(), file);
    for u in doc_file.imports() {
        if !u.is_namespace() || u.imported_ident() != head.ident {
            continue;
        }
        if rut_ast::parser::spec_kind(u.spec()) == Ok(SpecKind::Bare) {
            continue; // a dep namespace rides the dep lane
        }
        let module_path = doc_file.stamp.module_path.as_deref().unwrap_or("index.rut");
        let stem = rut_compiler::ModuleEdges::resolve(module_path, u.spec()).ok()?;
        let m = tree.row_of_stem(&stem)?;
        if tree.file_of(m).is_none() {
            continue;
        }
        return Some((tree, m));
    }
    None
}
