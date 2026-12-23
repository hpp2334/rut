use crate::id::{ScopeId, BOOT_SCOPE};
use crate::sym::{self, IdentId, Name};
use crate::types::{TyKind, TypeId, TypeTable};

// ---- the owner-anchored instantiation ledger ----
//
// Instantiation is owned by the declaring package: `Vec<i64>` is ONE row
// program-wide, wherever the bodies were compiled. Every program carries
// the canonical identity of the instantiations it holds — `(owner, decl,
// args)` — and link unifies rows sharing a key: the first module in link
// order claims the type row (and the instantiation's functions); later
// mirrors redirect onto the claim. This is the trait table's merge-by-name
// law, generalized to monomorphizations. Keys carry the ids' full
// identity, so a consumer's requests resolve against the
// instantiations the pack baked in.

/// One instantiation fn identity: which member of which owner-anchored
/// shape this compiled function instantiates. `subst`/`origins` carry the
/// completed substitution's VALUES in declaration order (the parameter
/// names are positional, never part of the key). `Lambda`/`ForOfEmit`
/// instantiations are absent — they are unit-local by construction and
/// never referenced across packages.
#[derive(Clone, Debug, PartialEq)]
pub enum InstFnKind {
    Free {
        name: Name,
        subst: Vec<TypeId>,
        origins: Vec<TypeId>,
    },
    Method {
        data: Name,
        name: Name,
        subst: Vec<TypeId>,
        origins: Vec<TypeId>,
    },
    HostThunk {
        /// the registration key (the embedder's binding name, plain text)
        name: Box<str>,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct InstFn {
    /// the declaring package's mount key (the pkg spec string)
    pub owner: Box<str>,
    pub kind: InstFnKind,
    /// this program's local fn id for the instantiation
    pub fid: u32,
}

// ---- the structural ledger canon ----
//
// One canonical spelling of a type for every ledger key: boot rows by
// local id, declared rows by `(scope, decl name)`, instantiation mirrors
// by `(base decl, args)`, structural family rows by `(tag, parts)`, and
// placeholder rows by the parameter id. It never names the local index of
// a minted row, so a request reads the same in every round and every
// unit of the session.

/// The structural instantiation-ledger key: an owner package spec, the
/// declared head, the canonical argument list, the method set and the
/// fn-vs-type flag.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct InstKey {
    pub owner: Box<str>,
    pub decl: IdentId,
    pub args: Vec<Canon>,
    pub methods: Vec<IdentId>,
    pub is_fn: bool,
}

/// A type's canonical structural identity ([`canon`]).
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Canon {
    Boot(u32),
    Decl(ScopeId, IdentId),
    Inst(ScopeId, IdentId, Vec<Canon>),
    Fam(IdentId, Vec<Canon>),
    Param(IdentId),
}

/// THE ledger canon: one structural key per type row.
pub fn canon(types: &TypeTable, t: TypeId) -> Canon {
    if t.scope_id() == BOOT_SCOPE {
        return Canon::Boot(t.local_id());
    }
    let row = types.type_at(t);
    if let Some(inst) = &row.inst {
        let base = types.type_at(inst.base);
        return Canon::Inst(
            inst.base.scope_id(),
            base.name.id,
            inst.args.iter().map(|&a| canon(types, a)).collect(),
        );
    }
    match &row.kind {
        TyKind::Param { name } => Canon::Param(name.id),
        TyKind::Array { elem } => Canon::Fam(row.name.id, vec![canon(types, *elem)]),
        TyKind::Map { key, val } => {
            Canon::Fam(row.name.id, vec![canon(types, *key), canon(types, *val)])
        }
        TyKind::Opt { elem } => Canon::Fam(row.name.id, vec![canon(types, *elem)]),
        TyKind::Fn { params, ret } => {
            let mut parts: Vec<Canon> = params.iter().map(|&p| canon(types, p)).collect();
            parts.push(canon(types, *ret));
            Canon::Fam(row.name.id, parts)
        }
        TyKind::Struct { fields } if row.name.id == sym::TUPLE => Canon::Fam(
            row.name.id,
            fields.iter().map(|f| canon(types, f.ty)).collect(),
        ),
        TyKind::Struct { fields } if row.name.id == sym::CELL => Canon::Fam(
            row.name.id,
            fields
                .iter()
                .map(|f| Canon::Fam(f.name.id, vec![canon(types, f.ty)]))
                .collect(),
        ),
        TyKind::AsyncFrame { fields, host } if row.name.id == sym::FRAME => {
            let mut parts: Vec<Canon> = fields
                .iter()
                .map(|f| Canon::Fam(f.name.id, vec![canon(types, f.ty)]))
                .collect();
            parts.push(Canon::Fam(
                crate::sym::BOOL,
                vec![Canon::Boot(*host as u32)],
            ));
            Canon::Fam(row.name.id, parts)
        }
        TyKind::Enum { members } if row.name.id == sym::CKPT => Canon::Fam(
            row.name.id,
            members
                .iter()
                .map(|(m, v)| {
                    let bits = *v as u64;
                    Canon::Fam(
                        m.id,
                        vec![Canon::Boot((bits >> 32) as u32), Canon::Boot(bits as u32)],
                    )
                })
                .collect(),
        ),
        TyKind::IfaceObj { base, args, .. } if row.name.id == sym::IFACE_OBJ => Canon::Fam(
            row.name.id,
            vec![Canon::Fam(
                *base,
                args.iter().map(|&a| canon(types, a)).collect(),
            )],
        ),
        _ => Canon::Decl(t.scope_id(), row.name.id),
    }
}

/// The anonymous structural families — exactly the rows the checker's
/// `mk_*` doors mint through `TypeTable::intern`: no declaration stands
/// behind them, so equal structure IS one type program-wide (the
/// family-claim law).
pub(crate) const fn is_anonymous_family_tag(tag: IdentId) -> bool {
    matches!(tag, sym::TUPLE | sym::OPT | sym::ARRAY | sym::MAP | sym::FN)
}

impl Canon {
    /// `Canon::Fam(tag, ..)` over an anonymous family tag.
    pub fn is_anonymous_family(&self) -> bool {
        matches!(self, Canon::Fam(tag, _) if is_anonymous_family_tag(*tag))
    }

    /// Names a `#param` placeholder at any depth (`Fam` and `Inst` parts
    /// walked) — a template's row, unit-local by construction: it never
    /// competes.
    pub fn names_placeholder(&self) -> bool {
        match self {
            Canon::Param(_) => true,
            Canon::Boot(_) | Canon::Decl(..) => false,
            Canon::Inst(_, _, parts) | Canon::Fam(_, parts) => {
                parts.iter().any(|p| p.names_placeholder())
            }
        }
    }
}
