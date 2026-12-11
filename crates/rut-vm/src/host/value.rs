//! The tagged `Value` for the host boundary.
use crate::heap::OpaqueRef;

// ---- the tagged Value exists only at the host boundary ----

#[derive(Clone)]
pub enum Value {
    Nil,
    I64(i64),
    F64(f64),
    Bool(bool),
    Str(String),
    /// `Vec<u8>` buffer crossing
    Bytes(Vec<u8>),
    /// an `Opaque` box — the one cell the host may hold and
    /// pass back; the handle owns one arena reference
    Opaque(OpaqueRef),
    /// a tuple crossing — records with numeric fields
    Tuple(Vec<Value>),
}

impl PartialEq for Value {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Value::Nil, Value::Nil) => true,
            (Value::I64(a), Value::I64(b)) => a == b,
            (Value::F64(a), Value::F64(b)) => a == b,
            (Value::Bool(a), Value::Bool(b)) => a == b,
            (Value::Str(a), Value::Str(b)) => a == b,
            (Value::Bytes(a), Value::Bytes(b)) => a == b,
            // boxes compare by identity — the payload's type is erased
            (Value::Opaque(a), Value::Opaque(b)) => a == b,
            (Value::Tuple(a), Value::Tuple(b)) => a == b,
            _ => false,
        }
    }
}

impl std::fmt::Debug for Value {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Value::Nil => write!(f, "Nil"),
            Value::I64(v) => write!(f, "I64({v})"),
            Value::F64(v) => write!(f, "F64({v})"),
            Value::Bool(v) => write!(f, "Bool({v})"),
            Value::Str(v) => write!(f, "Str({v:?})"),
            Value::Bytes(v) => write!(f, "Bytes(len {})", v.len()),
            Value::Opaque(_) => write!(f, "Opaque(<cell>)"),
            Value::Tuple(v) => write!(f, "Tuple({v:?})"),
        }
    }
}

impl Value {
    /// Boundary diagnostics: what a `Value` is, in words (`an opaque`, ...).
    pub fn kind_name(&self) -> &'static str {
        match self {
            Value::Nil => "nil",
            Value::I64(_) => "an integer",
            Value::F64(_) => "a float",
            Value::Bool(_) => "a bool",
            Value::Str(_) => "a string",
            Value::Bytes(_) => "bytes",
            Value::Opaque(_) => "an opaque",
            Value::Tuple(_) => "a tuple",
        }
    }
}
