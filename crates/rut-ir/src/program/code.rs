use crate::ops::{Label, Op, Reg};
use crate::sym::Name;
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
}

#[derive(Clone, Debug, PartialEq)]
pub struct IfaceDesc {
    pub name: Name,
    /// the interface declaration's own name — the base every
    /// instantiation of it keys by
    pub base: Name,
    /// the applied type arguments (placeholder rows for a generic trait's
    /// declaration descriptor; empty for a non-generic declaration)
    pub args: Vec<TypeId>,
    /// the trait's declared generic parameter count (0 for inst descriptors)
    pub generics: usize,
    pub methods: Vec<IfaceMethod>,
}

/// The dense runtime id of one host binding. Every host function row
/// carries one; the VM never sees the compiler's `HostKey`.
#[repr(transparent)]
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug, Default)]
pub struct HostBindingId(pub(crate) u32);

impl HostBindingId {
    /// The id for raw bits (the decode direction — fixtures, the driver's
    /// mapping pass). No validation: the compiler assigns every id.
    #[inline]
    pub const fn from_bits(bits: u32) -> HostBindingId {
        HostBindingId(bits)
    }

    /// The raw bits (the encode direction — indexing doors).
    #[inline]
    pub const fn as_bits(self) -> u32 {
        self.0
    }
}

impl std::fmt::Display for HostBindingId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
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
}

/// A host function row: no bytecode, no pools — one binding id, a
/// display-only label, and the crossing signature.
#[derive(Clone, Debug, PartialEq)]
pub struct HostFuncCode {
    /// the dense runtime host-binding id the boot join resolves
    pub binding: HostBindingId,
    /// the display label derived once from the compiler's host key;
    /// never a lookup key
    pub label: Box<str>,
    /// the full parameter list
    pub params: Vec<TypeId>,
    pub ret: TypeId,
}

/// One program function row: a rut body or a host row, dense in the
/// same function table.
#[derive(Clone, Debug, PartialEq)]
pub enum Func {
    Rut(FuncCode),
    Host(HostFuncCode),
}

impl Func {
    /// The row's display name: a rut body's own name or a host row's
    /// display label.
    pub fn name(&self) -> &str {
        match self {
            Func::Rut(f) => &f.name,
            Func::Host(h) => &h.label,
        }
    }

    /// The row's full parameter list.
    pub fn params(&self) -> &[TypeId] {
        match self {
            Func::Rut(f) => &f.params,
            Func::Host(h) => &h.params,
        }
    }

    /// The row's return type.
    pub fn ret(&self) -> TypeId {
        match self {
            Func::Rut(f) => f.ret,
            Func::Host(h) => h.ret,
        }
    }

    /// The rut body's op list (empty for a host row).
    pub fn code(&self) -> &[Op] {
        match self {
            Func::Rut(f) => &f.code,
            Func::Host(_) => &[],
        }
    }

    /// The rut body's row, if this is not a host row.
    pub fn as_rut(&self) -> Option<&FuncCode> {
        match self {
            Func::Rut(f) => Some(f),
            Func::Host(_) => None,
        }
    }

    /// The host row, if this is not a rut body.
    pub fn as_host(&self) -> Option<&HostFuncCode> {
        match self {
            Func::Host(h) => Some(h),
            Func::Rut(_) => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum ConstVal {
    I64(i64),
    F64(f64),
    Bool(bool),
    Str(String),
    /// a `typeid T` constant — the type id the constant names
    TypeId(TypeId),
}
