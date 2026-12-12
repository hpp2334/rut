//! The loaded-program artifact — what a linked program IS: [`Program`]
//! and the vocabulary it carries (function code, constants, trait
//! methods, instantiations). rut-lir / rut-driver emit it; rut-vm loads
//! and runs it; [`crate::wire`] is its encoding.

use crate::ops::{Label, Op, Reg};
use crate::surface::{Surface, TemplateRow, TemplateStub};
use crate::sym::{IdentId, Interner};
use crate::types::{TypeId, TypeTable};

#[derive(Clone, Debug, PartialEq)]
pub struct IfaceMethod {
    pub name: IdentId,
    /// the full signature — a receiver member's `params[0]` IS the
    /// receiver (the interface's own object type); a static member
    /// spells plain parameters only
    pub params: Vec<TypeId>,
    pub ret: TypeId,
    /// the member is `async` (a behavior flag — the impl-head check
    /// reads it)
    pub is_async: bool,
}

#[derive(Clone, Debug)]
pub struct IfaceDesc {
    pub name: IdentId,
    pub methods: Vec<IfaceMethod>,
}

#[derive(Clone, Debug)]
pub struct FuncCode {
    pub name: IdentId,
    /// the full parameter list — a method's `params[0]` IS the receiver
    pub params: Vec<TypeId>,
    pub ret: TypeId,
    pub n_captures: u32,
    pub regs: Vec<TypeId>,
    /// operand pool: the variadic `Reg` lists the ops address
    /// by `(off, argc)` span — append-only, build-time deduplicated
    pub argv: Vec<Reg>,
    /// branch-table pool: `BrTable` arms, addressed by `(off, count)`
    pub labels: Vec<Label>,
    pub code: Vec<Op>,
    /// pc → source byte offset (symbolication data)
    pub spans: Vec<(u32, u32)>,
    /// pc → (line, col) — the symbolication positions, PARALLEL
    /// to `spans` entry-for-entry (emit order = pc order; the passes
    /// preserve the pairing, and `pos` is filled AFTER them, at the
    /// driver, while the module source is in hand). Resolved 1-based;
    /// `0`/empty = stripped — symbolication degrades to pc-only text.
    pub pos: Vec<(u32, u32)>,
    /// host-function binding: `Some(id)` when the
    /// function has no rut body — `Op::Call` dispatches to the embedder's
    /// impl registered under `interner.name(id)` (the ONE name kind that
    /// is an id, like every other name in the program; the `Option` is
    /// the body-vs-thunk discriminant, not optional data).
    pub host_id: Option<IdentId>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ConstVal {
    I64(i64),
    F64(f64),
    Bool(bool),
    Str(String),
    /// a `typeid T` constant — a module-local `TypeId` at rest, rebased
    /// to the global type table at link
    TypeId(TypeId),
}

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

#[derive(Clone, Debug, Default)]
pub struct Program {
    pub name: String,
    /// the module's stable scope; `0` if unset
    pub scope: crate::id::ScopeId,
    /// the name context for every [`IdentId`] in this program — type
    /// names, field names, trait/method names, function names, exports,
    /// and the in-memory [`Surface`]. Self-contained: a decoded
    /// program rebuilds it from the binary's name table.
    pub interner: Interner,
    /// exported surface, for using modules — on the wire since v16
    /// (names are ids into this program's interner, and a decoded
    /// surface shares the rebuilt table)
    pub surface: Surface,
    pub types: TypeTable,
    pub ifaces: Vec<IfaceDesc>,
    /// global trait-method slots: (trait id, method index)
    pub iface_slots: Vec<(u32, u32)>,
    /// the declared-conformance pairs: (type, interface instantiation),
    /// sorted. A type implements an interface only by being in this table.
    pub type_impls: Vec<(TypeId, u32)>,
    /// per-type vtables: entry per type, mapping slot → func id
    pub vtables: Vec<Vec<Option<u32>>>,
    /// per-type disposal rows: entry per type, `Some(dispose func id)`
    /// when the type implements `Disposal` — the release path's table
    /// (the engine calls `dispose` at refcount zero; never a vtable
    /// slot). Module-local ids pre-link, global after.
    pub disposal_impls: Vec<Option<u32>>,
    pub consts: Vec<ConstVal>,
    pub funcs: Vec<FuncCode>,
    pub exports: Vec<(IdentId, u32)>,
    /// the owner-anchored instantiation ledger (see [`InstTy`])
    pub inst_types: Vec<InstTy>,
    /// the owner-anchored instantiation fn ledger (see [`InstFn`])
    pub inst_fns: Vec<InstFn>,
    /// the generic-body templates (v22): placeholder compilations of
    /// every exported generic decl, appended after `funcs` — the index
    /// the link lane monomorphizes from (see [`TemplateRow`]). Empty on
    /// the linked program: templates serve the pre-link owner mount.
    pub templates: Vec<TemplateRow>,
    /// the template window's bound-member stubs (see [`TemplateStub`])
    pub template_stubs: Vec<TemplateStub>,
    /// the first fid of the template window (v22): every func at or
    /// above it is template-derived (an exported template, a nested
    /// instantiation the template pass cascaded to, or a lambda minted
    /// inside one) — the link lane's materialization rematerializes
    /// each against the request's arguments. `funcs.len()` when the
    /// module ships no templates.
    pub template_first_fid: u32,
    /// the template window's END (exclusive): the func count the binary
    /// decoded with. Bodies the link lane materializes append BEYOND it
    /// — they are real instantiations, not window entries — so link's
    /// window drop stops here. `funcs.len()` on a fresh compile.
    pub template_end_fid: u32,
}

impl Program {
    /// The text of an interned name in this program.
    pub fn name_of(&self, id: IdentId) -> &str {
        self.interner.name(id)
    }

    /// A type's name — the display form of [`RutType::name`](crate::types::RutType).
    pub fn type_name(&self, id: TypeId) -> &str {
        self.interner.name(self.types.type_at(id).name)
    }

    /// A function's name.
    pub fn func_name(&self, f: &FuncCode) -> &str {
        self.interner.name(f.name)
    }

    /// The function a host-facing export name binds, if any. Linear over
    /// the (few) exports — the host calls by string, the table stores ids.
    pub fn export(&self, name: &str) -> Option<u32> {
        self.exports
            .iter()
            .find(|(n, _)| self.interner.name(*n) == name)
            .map(|(_, f)| *f)
    }
    pub fn slot_of(&self, iface_id: u32, method: u32) -> Option<u32> {
        self.iface_slots
            .iter()
            .position(|&(t, m)| t == iface_id && m == method)
            .map(|i| i as u32)
    }
}
