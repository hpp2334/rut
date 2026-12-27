//! The compilation roots — the ONE root-admission predicate (the
//! package-pipeline law's admission half): which bodies this package
//! compiles eagerly. `published` answers the pre-snapshot band (the
//! ids other packages bind), `private` the dead-code-checking tail, and
//! `templates` the exported generic declarations the generic-body
//! check compiles. The rule each predicate carries is the rule
//! `bodies.rs`' doc states; the tables are read by id, and no whole
//! table is ever cloned.
use rut_ast::{AnyHandle, Handle};
use rut_ir::program::Linkage;

use crate::filed::InFile;
use crate::keyed::{DeclSpec, NodeKey};
use crate::module_tree::ModuleId;
use crate::pkg::build::Build;
use crate::pkg::scope::PkgScope;
use crate::pkg::state::{BodyNode, BodySpec};

fn fn_node(key: &NodeKey) -> Option<InFile<Handle<rut_ast::FnNode>>> {
    let any = AnyHandle {
        kind: key.node.kind,
        idx: key.node.idx,
    };
    any.downcast::<rut_ast::FnNode>()
        .map(|h| InFile::new(key.module, h))
}

fn method_node(key: &NodeKey) -> Option<InFile<Handle<rut_ast::MethodDeclNode>>> {
    let any = AnyHandle {
        kind: key.node.kind,
        idx: key.node.idx,
    };
    any.downcast::<rut_ast::MethodDeclNode>()
        .map(|h| InFile::new(key.module, h))
}

/// The compilation roots: every `offer function` (read off the keyed
/// `DeclSpec::Function.offer` row), every non-generic exported function,
/// and every non-generic struct's `public` method. A module may have no
/// offers (pure library shape).
pub(crate) fn published(scope: &PkgScope, build: &Build) -> Vec<BodySpec> {
    let mut roots: Vec<BodySpec> = Vec::new();
    // offers first (the host-callable surface)
    for entry in build.decls() {
        let DeclSpec::Function {
            generics, offer, ..
        } = &entry.kind
        else {
            continue;
        };
        if !offer {
            continue;
        }
        if !fn_node(&entry.key).is_some_and(|n| n.get(scope.files()).body.is_some()) {
            continue;
        }
        let _ = generics;
        if let Some(node) = fn_node(&entry.key) {
            roots.push(BodySpec::plain(BodyNode::Free(scope.in_pkg(node))));
        }
    }
    // library surface: every non-generic `export function`
    for entry in build.decls() {
        let DeclSpec::Function {
            generics,
            linkage,
            offer,
            ..
        } = &entry.kind
        else {
            continue;
        };
        if *offer
            || entry.vis != rut_ast::Vis::Pub
            || !generics.is_empty()
            || *linkage != Linkage::Plain
        {
            continue;
        }
        let Some(node) = fn_node(&entry.key) else {
            continue;
        };
        if node.get(scope.files()).body.is_none() {
            continue;
        }
        roots.push(BodySpec::plain(BodyNode::Free(scope.in_pkg(node))));
    }
    // library surface, struct half: every non-generic struct's pub methods
    for entry in build.decls() {
        let DeclSpec::Struct {
            generics, methods, ..
        } = &entry.kind
        else {
            continue;
        };
        if !generics.is_empty() {
            continue;
        }
        for mkey in methods {
            let Some(m) = build.decl(mkey) else { continue };
            let DeclSpec::Method {
                vis, generics: mg, ..
            } = &m.kind
            else {
                continue;
            };
            if *vis != rut_ir::types::FieldVis::Pub || !mg.is_empty() {
                continue;
            }
            let Some(node) = method_node(mkey) else {
                continue;
            };
            if node.get(scope.files()).body.is_none() {
                continue;
            }
            roots.push(BodySpec::plain(BodyNode::Method(scope.in_pkg(node))));
        }
    }
    roots
}

/// The dead-code-checking roots: every private non-generic free function
/// and every non-public concrete method compiles too.
pub(crate) fn private(scope: &PkgScope, build: &Build) -> Vec<BodySpec> {
    let mut late_roots: Vec<BodySpec> = Vec::new();
    let files = scope.files();
    for entry in build.decls() {
        match &entry.kind {
            DeclSpec::Function {
                generics,
                linkage,
                offer,
                ..
            } => {
                if *offer
                    || !generics.is_empty()
                    || !matches!(linkage, Linkage::Plain)
                    || entry.vis == rut_ast::Vis::Pub
                {
                    continue;
                }
                let Some(node) = fn_node(&entry.key) else {
                    continue;
                };
                if node.get(files).body.is_none() {
                    continue;
                }
                late_roots.push(BodySpec::plain(BodyNode::Free(scope.in_pkg(node))));
            }
            DeclSpec::Struct {
                generics, methods, ..
            } => {
                if !generics.is_empty() {
                    continue;
                }
                for mkey in methods {
                    let Some(m) = build.decl(mkey) else { continue };
                    let DeclSpec::Method {
                        vis, generics: mg, ..
                    } = &m.kind
                    else {
                        continue;
                    };
                    if *vis == rut_ir::types::FieldVis::Pub || !mg.is_empty() {
                        continue;
                    }
                    let Some(node) = method_node(mkey) else {
                        continue;
                    };
                    if node.get(files).body.is_none() {
                        continue;
                    }
                    late_roots.push(BodySpec::plain(BodyNode::Method(scope.in_pkg(node))));
                }
            }
            _ => {}
        }
    }
    let _ = ModuleId::ROOT;
    late_roots
}
