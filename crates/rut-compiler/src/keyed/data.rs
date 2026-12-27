//! The compiled data: one package's tables, keyed rows and local ids.

use rut_ast::Vis;
use rut_ir::types::{FieldInfo, FieldVis, TyKind};
use rut_ir::{Interner, Name};

use crate::identity::Spec;
use crate::module_tree::ModuleId;

use super::key::{BodyKey, BoundRow, ConstValue, IfaceKey, NativeId, NodeKey, TypeKey};
use rut_ir::program::Linkage;

#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub(crate) struct CapabilityKey(pub(crate) Box<str>);

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) struct LocalTy(pub(crate) u32);
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) struct LocalBody(pub(crate) u32);
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) struct LocalIface(pub(crate) u32);
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) struct LocalConst(pub(crate) u32);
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
    matches!(ty, TypeKey::Fixed(id) if *id == rut_ir::types::TY_F64)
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
        is_async: bool,
        requires: Vec<BoundRow>,
        native: Option<NativeId>,
    },
    Function {
        generics: Vec<Name>,
        params: Vec<TypeKey>,
        ret: TypeKey,
        is_async: bool,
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
    pub(crate) is_async: bool,
    pub(crate) params: Vec<TypeKey>,
    pub(crate) ret: TypeKey,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct BodyEntry {
    pub(crate) key: BodyKey,
    pub(crate) code: Option<rut_ir::program::FuncCode>,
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

#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub(crate) enum ConstKey {
    Module(NodeKey),
    Value(ConstValue),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PoolConst {
    pub(crate) key: ConstKey,
    pub(crate) value: ConstValue,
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
    pub(crate) params: Vec<TypeKey>,
    pub(crate) ret: TypeKey,
    pub(crate) type_params: usize,
}

#[derive(Clone, Debug)]
pub(crate) struct PkgCompiledData {
    pub(crate) spec: Spec,
    pub(crate) modules: Vec<ModuleRow>,
    pub(crate) surfaces: Vec<ModuleSurface>,
    pub(crate) decls: Vec<DeclEntry>,
    pub(crate) types: Vec<TypeEntry>,
    pub(crate) ifaces: Vec<IfaceEntry>,
    pub(crate) bodies: Vec<BodyEntry>,
    pub(crate) consts: Vec<PoolConst>,
    pub(crate) specializations: Vec<Specialization>,
    pub(crate) templates: Vec<Template>,
    pub(crate) offers: Vec<(Name, LocalBody)>,
    pub(crate) dispatch: DispatchRows,
    pub(crate) host_rows: Vec<HostRowRecord>,
}

impl PkgCompiledData {
    pub(crate) fn decl(&self, key: &NodeKey) -> Option<&DeclEntry> {
        self.decls.iter().find(|d| &d.key == key)
    }
    pub(crate) fn type_entry(&self, key: &TypeKey) -> Option<&TypeEntry> {
        self.types.iter().find(|t| &t.key == key)
    }
    pub(crate) fn iface(&self, key: &IfaceKey) -> Option<&IfaceEntry> {
        self.ifaces.iter().find(|i| &i.key == key)
    }
    pub(crate) fn template(&self, decl: &NodeKey) -> Option<&Template> {
        self.templates.iter().find(|t| &t.decl == decl)
    }
    pub(crate) fn body(&self, key: &BodyKey) -> Option<LocalBody> {
        self.bodies
            .iter()
            .position(|b| &b.key == key)
            .map(|i| LocalBody(i as u32))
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
    pub(crate) fn registration(&self, key: &BodyKey) -> Option<Box<str>> {
        match key {
            BodyKey::Node { node, .. } => {
                let d = self.decl(node)?;
                match &d.kind {
                    DeclSpec::Function {
                        linkage: Linkage::Host,
                        ..
                    } => Some(crate::keyed::label::registration_string(
                        &self.spec,
                        self.module_path(node.module),
                        &d.name.text,
                        None,
                    )),
                    DeclSpec::Function {
                        linkage: Linkage::Intrinsic,
                        ..
                    } if self.spec.pkg() == rut_ir::sym::ENGINE_PKG
                        && d.name.text.starts_with("reflect_") =>
                    {
                        Some(format!("builtin::{}", d.name.text).into())
                    }
                    _ => None,
                }
            }
            BodyKey::HostFamily { of, family } => {
                let d = self.decl(of)?;
                let suffix = match family {
                    super::key::HostAsyncPart::Start => "__start",
                    super::key::HostAsyncPart::Yield => "__yield",
                    super::key::HostAsyncPart::Take => "__take",
                    super::key::HostAsyncPart::Cancel => "__cancel",
                };
                Some(crate::keyed::label::registration_string(
                    &self.spec,
                    self.module_path(of.module),
                    &d.name.text,
                    Some(suffix),
                ))
            }
            BodyKey::EngineNative(id) => {
                let e = crate::keyed::NativeTable::get().entry(*id)?;
                Some(format!("builtin::{}", e.host).into())
            }
        }
    }
    pub(crate) fn body_key_of(&self, decl: &NodeKey) -> BodyKey {
        if let Some(d) = self.decl(decl) {
            if let DeclSpec::Method {
                native: Some(id), ..
            } = &d.kind
            {
                return BodyKey::EngineNative(*id);
            }
        }
        BodyKey::Node {
            node: decl.clone(),
            type_args: Vec::new(),
        }
    }

    /// Re-mint every `Name` this package's compiled data carries into
    /// `names` — the crossing walker: one deep copy.
    pub(crate) fn in_names(&self, names: &mut Interner) -> PkgCompiledData {
        PkgCompiledData {
            spec: self.spec.clone(),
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
                                is_async: m.is_async,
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
                    code: b.code.clone(),
                })
                .collect(),
            consts: self
                .consts
                .iter()
                .map(|c| PoolConst {
                    key: match &c.key {
                        ConstKey::Module(n) => ConstKey::Module(n.clone()),
                        ConstKey::Value(v) => ConstKey::Value(v.in_names(names)),
                    },
                    value: c.value.in_names(names),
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
                    params: h.params.iter().map(|t| t.in_names(names)).collect(),
                    ret: h.ret.in_names(names),
                    type_params: h.type_params,
                })
                .collect(),
        }
    }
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
            is_async,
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
            is_async: *is_async,
            requires: requires.iter().map(|r| r.in_names(names)).collect(),
            native: *native,
        },
        DeclSpec::Function {
            generics,
            params,
            ret,
            is_async,
            linkage,
            requires,
            offer,
        } => DeclSpec::Function {
            generics: generics.iter().map(|n| n.in_names(names)).collect(),
            params: params.iter().map(|t| t.in_names(names)).collect(),
            ret: ret.in_names(names),
            is_async: *is_async,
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
