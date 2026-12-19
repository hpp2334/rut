use crate::ops::{Label, Op, Reg};
use crate::sym::{IdentId, Name};
use crate::types::TypeId;

// ---- the loaded program ----

#[derive(Clone, Debug, PartialEq)]
pub struct IfaceMethod {
    pub name: Name,
    /// the full signature — a receiver member's `params[0]` IS the
    /// receiver (the interface's own object type); a static member
    /// spells plain parameters only
    pub params: Vec<TypeId>,
    pub ret: TypeId,
    /// the member is `async` (a behavior flag — the impl-head check
    /// reads it)
    pub is_async: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct IfaceDesc {
    pub name: Name,
    /// the base trait's IdentId (session-global)
    pub base: IdentId,
    /// the applied type arguments (placeholder rows for a generic trait's
    /// declaration descriptor; empty for a non-generic declaration)
    pub args: Vec<TypeId>,
    /// the trait's declared generic parameter count (0 for inst descriptors)
    pub generics: usize,
    pub methods: Vec<IfaceMethod>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct FuncCode {
    /// the fn's display label — a source fn's own spelling, a
    /// machine-minted row's rendered name (rendered ONCE, at mint)
    pub name: Box<str>,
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
    /// pc → (pc, module_file, lo) — the op's byte offset INSIDE its
    /// module file, and that module file's row (symbolication data)
    pub spans: Vec<(u32, u32, u32)>,
    /// pc → (line, col) — the symbolication positions, PARALLEL
    /// to `spans` entry-for-entry (emit order = pc order; the passes
    /// preserve the pairing, and `pos` is filled AFTER them, at the
    /// driver, while the module source is in hand). Resolved 1-based;
    /// `0`/empty = stripped — symbolication degrades to pc-only text.
    pub pos: Vec<(u32, u32)>,
    /// host-function binding: `Some(key)` when the
    /// function has no rut body — `Op::Call` dispatches to the embedder's
    /// impl registered under that key (the registration string, the ONE
    /// name kind that is plain text; the `Option` is the body-vs-thunk
    /// discriminant, not optional data).
    pub host: Option<Box<str>>,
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
