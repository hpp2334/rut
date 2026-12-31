//! Wasm value/function signature vocabulary shared by every ABI table.

/// A core wasm value type.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Val {
    I32,
    I64,
    F32,
    F64,
}

impl Val {
    pub const fn name(self) -> &'static str {
        match self {
            Val::I32 => "i32",
            Val::I64 => "i64",
            Val::F32 => "f32",
            Val::F64 => "f64",
        }
    }
}

impl core::fmt::Display for Val {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(self.name())
    }
}

/// A wasm function signature: parameter types and optional result.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub struct Sig {
    pub params: &'static [Val],
    pub ret: Option<Val>,
}

impl Sig {
    pub const fn new(params: &'static [Val], ret: Option<Val>) -> Sig {
        Sig { params, ret }
    }

    pub const fn void(params: &'static [Val]) -> Sig {
        Sig { params, ret: None }
    }

    /// Exact signature text used in tables/tests, e.g. `(i32,i32)->i32`.
    pub fn display(&self) -> SigText<'_> {
        SigText(self)
    }
}

/// `Display` wrapper for a `Sig` that needs no heap.
pub struct SigText<'a>(pub &'a Sig);

impl core::fmt::Display for SigText<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("(")?;
        for (i, p) in self.0.params.iter().enumerate() {
            if i > 0 {
                f.write_str(",")?;
            }
            write!(f, "{p}")?;
        }
        f.write_str(")->")?;
        match self.0.ret {
            Some(r) => write!(f, "{r}"),
            None => f.write_str("()"),
        }
    }
}

/// Source-access helpers for signature slices.
pub const fn sig_eq(a: Sig, b: Sig) -> bool {
    if a.params.len() != b.params.len() || a.ret.is_some() != b.ret.is_some() {
        return false;
    }
    let mut i = 0;
    while i < a.params.len() {
        if !val_eq(a.params[i], b.params[i]) {
            return false;
        }
        i += 1;
    }
    match (a.ret, b.ret) {
        (Some(x), Some(y)) => val_eq(x, y),
        (None, None) => true,
        _ => false,
    }
}

const fn val_eq(a: Val, b: Val) -> bool {
    matches!(
        (a, b),
        (Val::I32, Val::I32) | (Val::I64, Val::I64) | (Val::F32, Val::F32) | (Val::F64, Val::F64)
    )
}

/// `const` equality usable in test assertions and validator lookups.
impl Val {
    pub const fn same(self, other: Val) -> bool {
        val_eq(self, other)
    }
}

impl Sig {
    pub const fn same(self, other: Sig) -> bool {
        sig_eq(self, other)
    }
}
