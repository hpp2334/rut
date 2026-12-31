//! The compiled data: one package's tables, keyed rows and local ids.

use std::collections::HashMap;

use crate::vocab::types::{FieldInfo, FieldVis, TyKind};
use crate::vocab::Name;
use rut_ast::lexer::span::Span;
use rut_ast::Interner;
use rut_ast::Vis;

use crate::key::Spec;
use crate::module_tree::ModuleId;

use super::key::{BodyKey, BoundRow, ConstValue, IfaceKey, IntrinsicId, NodeKey, TypeKey};
use crate::session::HostKey;
use crate::vocab::types::TypeId;
use crate::vocab::Linkage;

/// One interface method descriptor (semantic vocabulary carried by the
/// compiler's type table and the private Linker).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct IfaceMethod {
    pub(crate) name: Name,
    /// the full signature — a receiver member's `params[0]` IS the
    /// receiver (the interface's own object type); a static member
    /// spells plain parameters only
    pub(crate) params: Vec<TypeId>,
    pub(crate) ret: TypeId,
}

/// One interface descriptor (semantic vocabulary for vtables/dispatch).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct IfaceDesc {
    pub(crate) name: Name,
    /// the interface declaration's own name — the base every
    /// instantiation of it keys by
    pub(crate) base: Name,
    /// the applied type arguments (placeholder rows for a generic trait's
    /// declaration descriptor; empty for a non-generic declaration)
    pub(crate) args: Vec<TypeId>,
    /// the trait's declared generic parameter count (0 for inst descriptors)
    pub(crate) generics: usize,
    pub(crate) methods: Vec<IfaceMethod>,
}

#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub(crate) struct CapabilityKey(pub(crate) Box<str>);

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) struct LocalTy(pub(crate) u32);
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) struct LocalBody(pub(crate) u32);
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) struct LocalIface(pub(crate) u32);
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) struct LocalSlot(pub(crate) u32);

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ModuleRow {
    pub(crate) module_path: Box<str>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ModuleSurface {
    pub(crate) module: ModuleId,
    pub(crate) exports: Vec<ExportRow>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ExportRow {
    pub(crate) name: Name,
    pub(crate) vis: Vis,
    pub(crate) target: ExportTarget,
    pub(crate) gated: Option<CapabilityKey>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ExportTarget {
    Decl(NodeKey),
    Namespace(crate::keyed::ModuleRef),
}

/// A module const crosses packages iff its type is `f64` and its
/// value is a float literal (declared or negated) — derived from the
/// one `DeclSpec::Const` row, never stored.
pub(crate) fn const_crossable(ty: &TypeKey, value: &ConstValue) -> bool {
    matches!(ty, TypeKey::Fixed(id) if *id == crate::vocab::types::TY_F64)
        && matches!(value, ConstValue::Float(_))
}

#[derive(Clone, Debug)]
pub(crate) struct DeclEntry {
    pub(crate) key: NodeKey,
    pub(crate) name: Name,
    pub(crate) vis: Vis,
    pub(crate) gated: Option<CapabilityKey>,
    pub(crate) kind: DeclSpec,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum AliasTarget {
    Type(TypeKey),
    Union(Vec<TypeKey>),
}

#[derive(Clone, Debug)]
pub(crate) enum DeclSpec {
    Struct {
        generics: Vec<Name>,
        linkage: Linkage,
        fields: Vec<FieldRow>,
        impls: Vec<IfaceKey>,
        crossable_impls: Vec<IfaceKey>,
        requires: Vec<BoundRow>,
        methods: Vec<NodeKey>,
    },
    Enum {
        generics: Vec<Name>,
        members: Vec<(Name, i64)>,
    },
    Interface {
        generics: Vec<Name>,
        base: IfaceBase,
        args: Vec<TypeKey>,
        methods: Vec<NodeKey>,
    },
    Method {
        owner: NodeKey,
        takes_self: bool,
        vis: FieldVis,
        marker: Option<Name>,
        generics: Vec<Name>,
        params: Vec<TypeKey>,
        ret: TypeKey,
        requires: Vec<BoundRow>,
        native: Option<IntrinsicId>,
    },
    Function {
        generics: Vec<Name>,
        params: Vec<TypeKey>,
        ret: TypeKey,
        linkage: Linkage,
        requires: Vec<BoundRow>,
        offer: bool,
    },
    Const {
        ty: TypeKey,
        value: ConstValue,
    },
    Alias {
        target: AliasTarget,
    },
}

#[derive(Clone, Debug)]
pub(crate) struct FieldRow {
    pub(crate) key: NodeKey,
    pub(crate) name: Name,
    pub(crate) vis: FieldVis,
    pub(crate) is_const: bool,
    pub(crate) ty: TypeKey,
    pub(crate) init: Option<NodeKey>,
}

#[derive(Clone, Debug)]
pub(crate) struct TypeEntry {
    pub(crate) key: TypeKey,
    pub(crate) kind: TyKind,
    pub(crate) label: Option<Name>,
}

#[derive(Clone, Debug)]
pub(crate) struct IfaceEntry {
    pub(crate) key: IfaceKey,
    pub(crate) desc: IfaceDescKeys,
}

#[derive(Clone, Debug)]
pub(crate) enum IfaceBase {
    Ident(Name),
}

#[derive(Clone, Debug)]
pub(crate) struct IfaceDescKeys {
    pub(crate) base: IfaceBase,
    pub(crate) args: Vec<TypeKey>,
    pub(crate) generics: usize,
    pub(crate) methods: Vec<IfaceMethodKeys>,
}

#[derive(Clone, Debug)]
pub(crate) struct IfaceMethodKeys {
    pub(crate) name: Name,
    pub(crate) takes_self: bool,
    pub(crate) params: Vec<TypeKey>,
    pub(crate) ret: TypeKey,
}

/// A host body before the Linker runs: its compiler key and the local
/// type ids of its crossing signature. The Linker resolves the key to the
/// computed `HostBindingId` and emits one host demand / host body row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct HostBodyCode {
    pub(crate) host_key: HostKey,
    pub(crate) params: Vec<TypeId>,
    pub(crate) ret: TypeId,
}

/// One retained rut body: typed IR is the canonical emit source.
#[derive(Clone, Debug)]
pub(crate) struct RutBody {
    pub(crate) name: Box<str>,
    pub(crate) ir: crate::typed::TypedIr,
    pub(crate) params: Vec<TypeId>,
    pub(crate) ret: TypeId,
    pub(crate) n_captures: u32,
}

/// One compiled body's code: a retained typed body or a host row.
#[derive(Clone, Debug)]
pub(crate) enum BodyCode {
    Rut(RutBody),
    Host(HostBodyCode),
}

/// Where a code-less body slot was referenced from: the consumer module
/// and the source span of the call/value site. The Linker reports an
/// unresolved body at this site instead of a position-less internal error.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct BodySite {
    pub(crate) module: ModuleId,
    pub(crate) span: Span,
}

#[derive(Clone, Debug)]
pub(crate) struct BodyEntry {
    pub(crate) key: BodyKey,
    pub(crate) code: Option<BodyCode>,
    /// the originating call/value site; `None` for a compiler-synthesized
    /// body
    pub(crate) site: Option<BodySite>,
}

impl BodyEntry {
    pub(crate) fn key(&self) -> &BodyKey {
        &self.key
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Specialization {
    pub(crate) generic: NodeKey,
    pub(crate) type_args: Vec<TypeKey>,
    pub(crate) body: LocalBody,
}

#[derive(Clone, Debug)]
pub(crate) struct Template {
    pub(crate) decl: NodeKey,
    pub(crate) name: Name,
    pub(crate) params: Vec<super::key::GenericParamKey>,
    pub(crate) ir: crate::typed::TypedIr,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct DispatchRows {
    #[allow(clippy::type_complexity)] // the row pair is named by the contract
    pub(crate) vtables: Vec<(LocalTy, LocalIface, Vec<(LocalSlot, LocalBody)>)>,
    pub(crate) disposals: Vec<(LocalTy, LocalBody)>,
    pub(crate) type_impls: Vec<(LocalTy, LocalIface)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct HostRowRecord {
    pub(crate) key: BodyKey,
    pub(crate) decl: NodeKey,
    pub(crate) host_key: HostKey,
    pub(crate) params: Vec<TypeKey>,
    pub(crate) ret: TypeKey,
    pub(crate) type_params: usize,
    /// the declared cross-boundary shapes (leading type-id leaves included)
    pub(crate) params_shapes: Vec<rut_abi::shape::Shape>,
    /// the answer-only inner `T` shape (never a `Future` node)
    pub(crate) ret_shape: rut_abi::shape::Shape,
    pub(crate) is_async: bool,
    pub(crate) module_path: Box<str>,
    pub(crate) leaf: Box<str>,
}

/// The rows a package compile hands to `PkgCompiledData::assemble`:
/// every keyed family arrives as its ordered vector and the one door
/// builds the private position indices beside them.
pub(crate) struct PkgCompiledDataParts {
    pub(crate) spec: Spec,
    pub(crate) engine_builtin: bool,
    pub(crate) modules: Vec<ModuleRow>,
    pub(crate) surfaces: Vec<ModuleSurface>,
    pub(crate) decls: Vec<DeclEntry>,
    pub(crate) types: Vec<TypeEntry>,
    pub(crate) ifaces: Vec<IfaceEntry>,
    pub(crate) bodies: Vec<BodyEntry>,
    pub(crate) specializations: Vec<Specialization>,
    pub(crate) templates: Vec<Template>,
    pub(crate) offers: Vec<(Name, LocalBody)>,
    pub(crate) dispatch: DispatchRows,
    pub(crate) host_rows: Vec<HostRowRecord>,
}

#[derive(Clone, Debug)]
pub(crate) struct PkgCompiledData {
    pub(crate) spec: Spec,
    pub(crate) engine_builtin: bool,
    pub(crate) modules: Vec<ModuleRow>,
    pub(crate) surfaces: Vec<ModuleSurface>,
    pub(crate) decls: Vec<DeclEntry>,
    pub(crate) types: Vec<TypeEntry>,
    pub(crate) ifaces: Vec<IfaceEntry>,
    pub(crate) bodies: Vec<BodyEntry>,
    pub(crate) specializations: Vec<Specialization>,
    pub(crate) templates: Vec<Template>,
    pub(crate) offers: Vec<(Name, LocalBody)>,
    pub(crate) dispatch: DispatchRows,
    pub(crate) host_rows: Vec<HostRowRecord>,
    decl_index: HashMap<NodeKey, usize>,
    template_index: HashMap<NodeKey, usize>,
    type_index: HashMap<TypeKey, usize>,
    iface_index: HashMap<IfaceKey, usize>,
    body_index: HashMap<BodyKey, usize>,
}

/// One package's compiled-data rows indexed by key: the Linker's
/// constant-time lookups (no linear scan over the row vectors).
pub(crate) struct PkgIndex<'a> {
    data: &'a PkgCompiledData,
}

impl<'a> PkgIndex<'a> {
    pub(crate) fn new(data: &'a PkgCompiledData) -> PkgIndex<'a> {
        PkgIndex { data }
    }

    pub(crate) fn data(&self) -> &'a PkgCompiledData {
        self.data
    }

    pub(crate) fn decl(&self, key: &NodeKey) -> Option<&'a DeclEntry> {
        self.data.decl(key)
    }

    pub(crate) fn type_entry(&self, key: &TypeKey) -> Option<&'a TypeEntry> {
        self.data.type_entry(key)
    }

    pub(crate) fn iface(&self, key: &IfaceKey) -> Option<&'a IfaceEntry> {
        self.data.iface(key)
    }

    pub(crate) fn body(&self, key: &BodyKey) -> Option<LocalBody> {
        self.data.body(key)
    }
}

impl PkgCompiledData {
    /// The one construction door: takes the ordered row vectors and
    /// builds each keyed family's position index in the same pass.
    pub(crate) fn assemble(parts: PkgCompiledDataParts) -> PkgCompiledData {
        let PkgCompiledDataParts {
            spec,
            engine_builtin,
            modules,
            surfaces,
            decls,
            types,
            ifaces,
            bodies,
            specializations,
            templates,
            offers,
            dispatch,
            host_rows,
        } = parts;
        let decl_index = unique_index(decls.len(), |i| decls[i].key.clone());
        let template_index = unique_index(templates.len(), |i| templates[i].decl.clone());
        let type_index = unique_index(types.len(), |i| types[i].key.clone());
        let iface_index = unique_index(ifaces.len(), |i| ifaces[i].key.clone());
        let body_index = unique_index(bodies.len(), |i| bodies[i].key.clone());
        PkgCompiledData {
            spec,
            engine_builtin,
            modules,
            surfaces,
            decls,
            types,
            ifaces,
            bodies,
            specializations,
            templates,
            offers,
            dispatch,
            host_rows,
            decl_index,
            template_index,
            type_index,
            iface_index,
            body_index,
        }
    }

    /// The keyed view of this package's rows.
    pub(crate) fn index(&self) -> PkgIndex<'_> {
        PkgIndex::new(self)
    }

    pub(crate) fn decl(&self, key: &NodeKey) -> Option<&DeclEntry> {
        let &i = self.decl_index.get(key)?;
        self.decls.get(i)
    }

    pub(crate) fn type_entry(&self, key: &TypeKey) -> Option<&TypeEntry> {
        let &i = self.type_index.get(key)?;
        self.types.get(i)
    }

    pub(crate) fn iface(&self, key: &IfaceKey) -> Option<&IfaceEntry> {
        let &i = self.iface_index.get(key)?;
        self.ifaces.get(i)
    }

    pub(crate) fn template(&self, decl: &NodeKey) -> Option<&Template> {
        let &i = self.template_index.get(decl)?;
        self.templates.get(i)
    }

    pub(crate) fn body(&self, key: &BodyKey) -> Option<LocalBody> {
        let &i = self.body_index.get(key)?;
        Some(LocalBody(i as u32))
    }

    pub(crate) fn surface(&self, module: ModuleId) -> &[ExportRow] {
        self.surfaces
            .get(module.0 as usize)
            .map(|s| s.exports.as_slice())
            .unwrap_or(&[])
    }
    pub(crate) fn module_path(&self, module: ModuleId) -> &str {
        self.modules
            .get(module.0 as usize)
            .map(|m| &*m.module_path)
            .unwrap_or("")
    }

    /// Re-mint every `Name` this package's compiled data carries into
    /// `names` — the crossing walker: one deep copy.
    pub(crate) fn in_names(&self, names: &mut Interner) -> PkgCompiledData {
        PkgCompiledData::assemble(PkgCompiledDataParts {
            spec: self.spec.clone(),
            engine_builtin: self.engine_builtin,
            modules: self.modules.clone(),
            surfaces: self
                .surfaces
                .iter()
                .map(|s| ModuleSurface {
                    module: s.module,
                    exports: s
                        .exports
                        .iter()
                        .map(|e| ExportRow {
                            name: e.name.in_names(names),
                            vis: e.vis,
                            target: e.target.clone(),
                            gated: e.gated.clone(),
                        })
                        .collect(),
                })
                .collect(),
            decls: self
                .decls
                .iter()
                .map(|d| DeclEntry {
                    key: d.key.clone(),
                    name: d.name.in_names(names),
                    vis: d.vis,
                    gated: d.gated.clone(),
                    kind: decl_spec_in_names(&d.kind, names),
                })
                .collect(),
            types: self
                .types
                .iter()
                .map(|t| TypeEntry {
                    key: t.key.in_names(names),
                    kind: kind_in_names(&t.kind, names),
                    label: t.label.as_ref().map(|n| n.in_names(names)),
                })
                .collect(),
            ifaces: self
                .ifaces
                .iter()
                .map(|i| IfaceEntry {
                    key: i.key.in_names(names),
                    desc: IfaceDescKeys {
                        base: iface_base_in_names(&i.desc.base, names),
                        args: i.desc.args.iter().map(|t| t.in_names(names)).collect(),
                        generics: i.desc.generics,
                        methods: i
                            .desc
                            .methods
                            .iter()
                            .map(|m| IfaceMethodKeys {
                                name: m.name.in_names(names),
                                takes_self: m.takes_self,
                                params: m.params.iter().map(|t| t.in_names(names)).collect(),
                                ret: m.ret.in_names(names),
                            })
                            .collect(),
                    },
                })
                .collect(),
            bodies: self
                .bodies
                .iter()
                .map(|b| BodyEntry {
                    key: b.key.in_names(names),
                    site: b.site,
                    code: b.code.as_ref().map(|code| match code {
                        BodyCode::Rut(rb) => BodyCode::Rut(RutBody {
                            name: rb.name.clone(),
                            ir: rb.ir.in_names(names),
                            params: rb.params.clone(),
                            ret: rb.ret,
                            n_captures: rb.n_captures,
                        }),
                        BodyCode::Host(hb) => BodyCode::Host(HostBodyCode {
                            host_key: hb.host_key.clone(),
                            params: hb.params.clone(),
                            ret: hb.ret,
                        }),
                    }),
                })
                .collect(),
            specializations: self
                .specializations
                .iter()
                .map(|s| Specialization {
                    generic: s.generic.clone(),
                    type_args: s.type_args.iter().map(|t| t.in_names(names)).collect(),
                    body: s.body,
                })
                .collect(),
            templates: self
                .templates
                .iter()
                .map(|t| Template {
                    decl: t.decl.clone(),
                    name: t.name.in_names(names),
                    params: t.params.iter().map(|p| p.in_names(names)).collect(),
                    ir: t.ir.in_names(names),
                })
                .collect(),
            offers: self
                .offers
                .iter()
                .map(|(n, b)| (n.in_names(names), *b))
                .collect(),
            dispatch: self.dispatch.clone(),
            host_rows: self
                .host_rows
                .iter()
                .map(|h| HostRowRecord {
                    key: h.key.in_names(names),
                    decl: h.decl.clone(),
                    host_key: h.host_key.clone(),
                    params: h.params.iter().map(|t| t.in_names(names)).collect(),
                    ret: h.ret.in_names(names),
                    type_params: h.type_params,
                    params_shapes: h.params_shapes.clone(),
                    ret_shape: h.ret_shape,
                    is_async: h.is_async,
                    module_path: h.module_path.clone(),
                    leaf: h.leaf.clone(),
                })
                .collect(),
        })
    }
}

/// Build one keyed family's position index; duplicate keys are a
/// construction bug, never a user diagnostic.
fn unique_index<K: Eq + std::hash::Hash>(
    len: usize,
    mut key: impl FnMut(usize) -> K,
) -> HashMap<K, usize> {
    let mut index = HashMap::with_capacity(len);
    for i in 0..len {
        let k = key(i);
        let prev = index.insert(k, i);
        debug_assert!(prev.is_none(), "duplicate keyed row in PkgCompiledData");
    }
    index
}

fn iface_base_in_names(base: &IfaceBase, names: &mut Interner) -> IfaceBase {
    match base {
        IfaceBase::Ident(n) => IfaceBase::Ident(n.in_names(names)),
    }
}

fn decl_spec_in_names(kind: &DeclSpec, names: &mut Interner) -> DeclSpec {
    match kind {
        DeclSpec::Struct {
            generics,
            linkage,
            fields,
            impls,
            crossable_impls,
            requires,
            methods,
        } => DeclSpec::Struct {
            generics: generics.iter().map(|n| n.in_names(names)).collect(),
            linkage: *linkage,
            fields: fields
                .iter()
                .map(|f| FieldRow {
                    key: f.key.clone(),
                    name: f.name.in_names(names),
                    vis: f.vis,
                    is_const: f.is_const,
                    ty: f.ty.in_names(names),
                    init: f.init.clone(),
                })
                .collect(),
            impls: impls.iter().map(|i| i.in_names(names)).collect(),
            crossable_impls: crossable_impls.iter().map(|i| i.in_names(names)).collect(),
            requires: requires.iter().map(|r| r.in_names(names)).collect(),
            methods: methods.clone(),
        },
        DeclSpec::Enum { generics, members } => DeclSpec::Enum {
            generics: generics.iter().map(|n| n.in_names(names)).collect(),
            members: members
                .iter()
                .map(|(n, v)| (n.in_names(names), *v))
                .collect(),
        },
        DeclSpec::Interface {
            generics,
            base,
            args,
            methods,
        } => DeclSpec::Interface {
            generics: generics.iter().map(|n| n.in_names(names)).collect(),
            base: iface_base_in_names(base, names),
            args: args.iter().map(|t| t.in_names(names)).collect(),
            methods: methods.clone(),
        },
        DeclSpec::Method {
            owner,
            takes_self,
            vis,
            marker,
            generics,
            params,
            ret,
            requires,
            native,
        } => DeclSpec::Method {
            owner: owner.clone(),
            takes_self: *takes_self,
            vis: *vis,
            marker: marker.as_ref().map(|n| n.in_names(names)),
            generics: generics.iter().map(|n| n.in_names(names)).collect(),
            params: params.iter().map(|t| t.in_names(names)).collect(),
            ret: ret.in_names(names),
            requires: requires.iter().map(|r| r.in_names(names)).collect(),
            native: *native,
        },
        DeclSpec::Function {
            generics,
            params,
            ret,
            linkage,
            requires,
            offer,
        } => DeclSpec::Function {
            generics: generics.iter().map(|n| n.in_names(names)).collect(),
            params: params.iter().map(|t| t.in_names(names)).collect(),
            ret: ret.in_names(names),
            linkage: *linkage,
            requires: requires.iter().map(|r| r.in_names(names)).collect(),
            offer: *offer,
        },
        DeclSpec::Const { ty, value } => DeclSpec::Const {
            ty: ty.in_names(names),
            value: value.in_names(names),
        },
        DeclSpec::Alias { target } => DeclSpec::Alias {
            target: match target {
                AliasTarget::Type(t) => AliasTarget::Type(t.in_names(names)),
                AliasTarget::Union(ts) => {
                    AliasTarget::Union(ts.iter().map(|t| t.in_names(names)).collect())
                }
            },
        },
    }
}

/// Re-mint every `Name` a type kind carries into `names`: struct
/// fields, enum members, a generic parameter and an interface object's
/// base name.
pub(crate) fn kind_in_names(kind: &TyKind, names: &mut Interner) -> TyKind {
    match kind {
        TyKind::Struct { fields } => TyKind::Struct {
            fields: fields
                .iter()
                .map(|f| FieldInfo {
                    name: f.name.in_names(names),
                    ty: f.ty,
                    vis: f.vis,
                    is_const: f.is_const,
                })
                .collect(),
        },
        TyKind::Enum { members } => TyKind::Enum {
            members: members
                .iter()
                .map(|(n, v)| (n.in_names(names), *v))
                .collect(),
        },
        TyKind::Param { name } => TyKind::Param {
            name: name.in_names(names),
        },
        TyKind::IfaceObj {
            iface_id,
            base,
            args,
        } => TyKind::IfaceObj {
            iface_id: *iface_id,
            base: base.in_names(names),
            args: args.clone(),
        },
        other => other.clone(),
    }
}
