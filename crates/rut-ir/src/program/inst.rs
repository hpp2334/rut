use crate::sym::IdentId;
use crate::types::TypeId;

/// One exported GENERIC body's template row (v22): the placeholder
/// compilation a generic-owning package ships INSIDE its binary, so a
/// consumer-spelled shape (`decode_json<Todo>` — a request the pack-time
/// closure never saw) monomorphizes at link by id substitution. The row
/// is the INDEX — the body itself is an ordinary `FuncCode` appended
/// after the module's functions (`fid`), compiled once at pack against
/// the `#<param>` placeholder rows (`param_rows`, declaration order).
#[derive(Clone, Debug, PartialEq)]
pub struct TemplateRow {
    pub kind: TemplateKind,
    /// the `#<param>` placeholder rows, in declaration order — the
    /// substitution source the link lane maps onto a request's args
    pub param_rows: Vec<TypeId>,
    /// the bound names from `requires` (diagnostics only)
    pub bounds: Vec<IdentId>,
    /// the appended FuncCode (>= the template window's first fid)
    pub fid: u32,
}

/// Which decl a [`TemplateRow`] compiles: a free generic fn or a
/// method (a generic struct's member, or a generic method on a plain
/// struct — `data` names the struct).
#[derive(Clone, Debug, PartialEq)]
pub enum TemplateKind {
    Free { name: IdentId },
    Method { data: IdentId, name: IdentId },
}

/// One bound-member placeholder call inside a template body (v22): a
/// member the placeholder row itself cannot name (`T::decode(r)` /
/// `v.encode(w)`). The template's call aims at a bodyless stub (`fid`);
/// the link-side materialization resolves the stub against the concrete
/// argument's own inherent surface and rewrites the operand. `param` is
/// the placeholder row the call dispatches on (a template window row —
/// the substitution maps it to the concrete argument).
#[derive(Clone, Debug, PartialEq)]
pub struct TemplateStub {
    /// the bodyless placeholder fn the template's call aims at
    pub fid: u32,
    /// the template parameter placeholder row the call dispatches on
    pub param: TypeId,
    /// the member name (`decode`, `encode`, ..)
    pub member: IdentId,
}

// ---- the owner-anchored instantiation ledger ----
//
// Instantiation is owned by the declaring package: `Vec<i64>` is ONE row
// program-wide, wherever the bodies were compiled. Every program carries
// the canonical identity of the instantiations it holds — `(owner, decl,
// args)` — and link unifies rows sharing a key: the first module in link
// order claims the type row (and the instantiation's functions); later
// mirrors redirect onto the claim. This is the trait table's merge-by-name
// law, generalized to monomorphizations. Keys cross binaries (the rows
// ride the wire), so a consumer compiled against a packaged binary
// resolves its requests against the instantiations the pack baked in.

/// One instantiation's type row: the declaring package (`owner`, an
/// interned pkg spec), the declared struct/struct name, the concrete type
/// arguments, and the program-local row the instantiation interned into.
/// `args` are `TypeId`s into this program's table — foreign arguments
/// keep their declaring scope (`pack(scope, local)`), which is what makes
/// the key comparable across programs (both sides spell the requester's
/// block the same way).
#[derive(Clone, Debug, PartialEq)]
pub struct InstTy {
    pub owner: IdentId,
    pub decl: IdentId,
    pub args: Vec<TypeId>,
    pub ty: TypeId,
}

/// One instantiation fn identity: which member of which owner-anchored
/// shape this compiled function instantiates. `subst`/`origins` carry the
/// completed substitution's VALUES in declaration order (the parameter
/// names are positional, never part of the key). `Lambda`/`ForOfEmit`
/// instantiations are absent — they are unit-local by construction and
/// never referenced across packages.
#[derive(Clone, Debug, PartialEq)]
pub enum InstFnKind {
    Free {
        name: IdentId,
        subst: Vec<TypeId>,
        origins: Vec<TypeId>,
    },
    Method {
        data: IdentId,
        name: IdentId,
        subst: Vec<TypeId>,
        origins: Vec<TypeId>,
    },
    HostThunk {
        name: IdentId,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct InstFn {
    pub owner: IdentId,
    pub kind: InstFnKind,
    /// this program's local fn id for the instantiation
    pub fid: u32,
}
