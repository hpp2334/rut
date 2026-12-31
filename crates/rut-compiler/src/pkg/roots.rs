//! The compilation roots — the ONE root-admission predicate (the
//! package-pipeline law's admission half): which bodies this package
//! compiles eagerly. `roots` answers a band's bodies (`Published` before
//! the snapshot seam — the ids other packages bind — and `Private` the
//! dead-code-checking tail), and `body_key_of` is the one home of a
//! body spec's key. The rule each predicate carries is the rule
//! `bodies.rs`' doc states; the tables are read by id, and no whole
//! table is ever cloned.
use crate::vocab::Linkage;
use rut_ast::{AnyHandle, Handle};

use crate::filed::InFile;
use crate::keyed::{BodyKey, DeclSpec, NodeId, NodeKey};
use crate::pkg::state::{BodyNode, BodySpec};
use crate::pkg::Compile;

/// The two body bands: published before the exports seam, private after it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Band {
    Published,
    Private,
}

impl Compile<'_> {
    /// The compilation roots of one band.
    pub(crate) fn roots(&self, band: Band) -> Vec<BodySpec> {
        match band {
            Band::Published => self.published_roots(),
            Band::Private => self.private_roots(),
        }
    }

    /// The pre-snapshot band: every `offer function` (read off the keyed
    /// `DeclSpec::Function.offer` row), every non-generic exported function,
    /// and every non-generic struct's `public` method. A module may have no
    /// offers (pure library shape).
    fn published_roots(&self) -> Vec<BodySpec> {
        let mut roots: Vec<BodySpec> = Vec::new();
        // offers first (the host-callable surface)
        for entry in self.build.decls() {
            let DeclSpec::Function {
                generics, offer, ..
            } = &entry.kind
            else {
                continue;
            };
            if !offer {
                continue;
            }
            if !fn_node(&entry.key).is_some_and(|n| n.get(self.scope.files()).body.is_some()) {
                continue;
            }
            let _ = generics;
            if let Some(node) = fn_node(&entry.key) {
                roots.push(BodySpec::plain(BodyNode::Free(self.scope.in_pkg(node))));
            }
        }
        // library surface: every non-generic `export function`
        for entry in self.build.decls() {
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
            if node.get(self.scope.files()).body.is_none() {
                continue;
            }
            roots.push(BodySpec::plain(BodyNode::Free(self.scope.in_pkg(node))));
        }
        // library surface, struct half: every non-generic struct's pub methods
        for entry in self.build.decls() {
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
                let Some(m) = self.build.decl(mkey) else {
                    continue;
                };
                let DeclSpec::Method {
                    vis, generics: mg, ..
                } = &m.kind
                else {
                    continue;
                };
                if *vis != crate::vocab::types::FieldVis::Pub || !mg.is_empty() {
                    continue;
                }
                let Some(node) = method_node(mkey) else {
                    continue;
                };
                if node.get(self.scope.files()).body.is_none() {
                    continue;
                }
                roots.push(BodySpec::plain(BodyNode::Method(self.scope.in_pkg(node))));
            }
        }
        roots
    }

    /// The dead-code-checking roots: every private non-generic free function
    /// and every non-public concrete method compiles too.
    fn private_roots(&self) -> Vec<BodySpec> {
        let mut late_roots: Vec<BodySpec> = Vec::new();
        let files = self.scope.files();
        for entry in self.build.decls() {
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
                    late_roots.push(BodySpec::plain(BodyNode::Free(self.scope.in_pkg(node))));
                }
                DeclSpec::Struct {
                    generics, methods, ..
                } => {
                    if !generics.is_empty() {
                        continue;
                    }
                    for mkey in methods {
                        let Some(m) = self.build.decl(mkey) else {
                            continue;
                        };
                        let DeclSpec::Method {
                            vis, generics: mg, ..
                        } = &m.kind
                        else {
                            continue;
                        };
                        if *vis == crate::vocab::types::FieldVis::Pub || !mg.is_empty() {
                            continue;
                        }
                        let Some(node) = method_node(mkey) else {
                            continue;
                        };
                        if node.get(files).body.is_none() {
                            continue;
                        }
                        late_roots.push(BodySpec::plain(BodyNode::Method(self.scope.in_pkg(node))));
                    }
                }
                _ => {}
            }
        }
        late_roots
    }
}

/// The ONE home of a body spec's key.
pub(crate) fn body_key_of(inst: &BodySpec) -> BodyKey {
    let type_args = Vec::new();
    let node = match &inst.key {
        BodyNode::Free(at) => NodeKey {
            pkg: at.pkg.clone(),
            module: at.at.file,
            node: NodeId {
                kind: at.at.value.any().kind,
                idx: at.at.value.any().idx,
            },
        },
        BodyNode::Method(at) => NodeKey {
            pkg: at.pkg.clone(),
            module: at.at.file,
            node: NodeId {
                kind: at.at.value.any().kind,
                idx: at.at.value.any().idx,
            },
        },
    };
    BodyKey::Node { node, type_args }
}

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
