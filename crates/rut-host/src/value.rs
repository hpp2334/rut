//! Concrete host boundary values, the opaque token, traps and the typed
//! `HostArgs`/`HostRet` conversion traits.

use std::fmt;
use std::sync::Arc;

use crate::opaque::OpaqueOwner;
use crate::TrapKind;

/// One host-boundary value (encoded into normalized packets by `rut-host`).
#[derive(Clone, Debug)]
pub enum HostValue {
    Nil,
    Bool(bool),
    I8(i8),
    I16(i16),
    I32(i32),
    I64(i64),
    U8(u8),
    U16(u16),
    U32(u32),
    U64(u64),
    F32(f32),
    F64(f64),
    Str(String),
    Bytes(Vec<u8>),
    Array(Vec<HostValue>),
    Tuple(Vec<HostValue>),
    Record {
        type_name: String,
        fields: Vec<(String, HostValue)>,
    },
    Option(Option<Box<HostValue>>),
    Opaque(HostOpaque),
}

/// A host opaque token: one OpaqueTable ref, generation-checked against reset.
pub struct HostOpaque {
    pub(crate) handle: u32,
    pub(crate) generation: u64,
    pub(crate) owner: Arc<OpaqueOwner>,
}

impl HostOpaque {
    /// A null opaque placeholder (`opaque(nil)`).
    pub fn nil() -> HostOpaque {
        HostOpaque {
            handle: 0,
            generation: 0,
            owner: Arc::new(OpaqueOwner {
                table: Arc::new(std::sync::Mutex::new(crate::opaque::OpaqueTable::new())),
            }),
        }
    }

    /// True when this token is the null opaque placeholder.
    pub fn is_nil(&self) -> bool {
        self.handle == 0
    }

    /// The current global opaque handle; stale tokens after reset return an
    /// `Invalid` trap.
    pub fn handle(&self) -> Result<u32, Trap> {
        if self.handle == 0 {
            return Ok(0);
        }
        let table = self.owner.table.lock().unwrap();
        table.token_current(self.generation, self.handle)?;
        Ok(self.handle)
    }

    pub(crate) fn raw_handle(&self) -> u32 {
        self.handle
    }

    pub(crate) fn assert_current(&self) -> Result<(), Trap> {
        if self.handle == 0 {
            return Ok(());
        }
        let table = self.owner.table.lock().unwrap();
        table.token_current(self.generation, self.handle)
    }

    pub(crate) fn from_shared(
        table: Arc<std::sync::Mutex<crate::opaque::OpaqueTable>>,
        generation: u64,
        handle: u32,
    ) -> HostOpaque {
        HostOpaque {
            handle,
            generation,
            owner: Arc::new(OpaqueOwner { table }),
        }
    }
}

impl Clone for HostOpaque {
    fn clone(&self) -> HostOpaque {
        if self.handle != 0 {
            let mut table = self.owner.table.lock().unwrap();
            table.retain_token(self.generation, self.handle);
        }
        HostOpaque {
            handle: self.handle,
            generation: self.generation,
            owner: self.owner.clone(),
        }
    }
}

impl Drop for HostOpaque {
    fn drop(&mut self) {
        if self.handle != 0 {
            let mut table = self.owner.table.lock().unwrap();
            table.drop_token(self.generation, self.handle);
        }
    }
}

impl fmt::Debug for HostOpaque {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HostOpaque")
            .field("handle", &self.handle)
            .field("generation", &self.generation)
            .finish()
    }
}

/// A host trap / fault record, filled from runtime trap packets.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Trap {
    pub kind: TrapKind,
    pub message: String,
    pub span_start: u32,
    pub span_end: u32,
    pub trace: Vec<String>,
    pub truncated: bool,
}

impl Trap {
    pub fn new(kind: TrapKind, message: impl Into<String>) -> Trap {
        Trap {
            kind,
            message: message.into(),
            span_start: 0,
            span_end: 0,
            trace: Vec::new(),
            truncated: false,
        }
    }
}

impl fmt::Display for Trap {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.kind.name(), self.message)
    }
}

impl std::error::Error for Trap {}

/// A policy configuration refusal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PolicyError(pub String);

impl fmt::Display for PolicyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for PolicyError {}

/// A fuel control refusal (e.g. `set_fuel` while a wasm call is active).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FuelError(pub String);

impl fmt::Display for FuelError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for FuelError {}

/// Typed arguments for `HostEngine::call_offer`.
pub trait HostArgs {
    fn into_host_values(self) -> Result<Vec<HostValue>, Trap>;
}

/// Typed result of `HostEngine::call_offer`.
pub trait HostRet: Sized {
    fn from_host_value(v: HostValue) -> Result<Self, Trap>;
}

fn bad_value(msg: &str) -> Trap {
    Trap::new(TrapKind::Invalid, msg)
}

macro_rules! host_args_scalar {
    ($t:ty, $variant:ident) => {
        impl HostArgs for $t {
            fn into_host_values(self) -> Result<Vec<HostValue>, Trap> {
                Ok(vec![HostValue::$variant(self)])
            }
        }
    };
}

host_args_scalar!(bool, Bool);
host_args_scalar!(i8, I8);
host_args_scalar!(i16, I16);
host_args_scalar!(i32, I32);
host_args_scalar!(i64, I64);
host_args_scalar!(u8, U8);
host_args_scalar!(u16, U16);
host_args_scalar!(u32, U32);
host_args_scalar!(u64, U64);
host_args_scalar!(f32, F32);
host_args_scalar!(f64, F64);

impl HostArgs for () {
    fn into_host_values(self) -> Result<Vec<HostValue>, Trap> {
        Ok(Vec::new())
    }
}

impl HostArgs for String {
    fn into_host_values(self) -> Result<Vec<HostValue>, Trap> {
        Ok(vec![HostValue::Str(self)])
    }
}

impl HostArgs for &str {
    fn into_host_values(self) -> Result<Vec<HostValue>, Trap> {
        Ok(vec![HostValue::Str(self.to_owned())])
    }
}

impl HostArgs for Vec<u8> {
    fn into_host_values(self) -> Result<Vec<HostValue>, Trap> {
        Ok(vec![HostValue::Bytes(self)])
    }
}

impl HostArgs for Vec<HostValue> {
    fn into_host_values(self) -> Result<Vec<HostValue>, Trap> {
        Ok(self)
    }
}

impl HostArgs for HostOpaque {
    fn into_host_values(self) -> Result<Vec<HostValue>, Trap> {
        Ok(vec![HostValue::Opaque(self)])
    }
}

impl HostArgs for HostValue {
    fn into_host_values(self) -> Result<Vec<HostValue>, Trap> {
        Ok(vec![self])
    }
}

impl<T: HostArgs> HostArgs for Option<T> {
    fn into_host_values(self) -> Result<Vec<HostValue>, Trap> {
        match self {
            None => Ok(vec![HostValue::Option(None)]),
            Some(v) => {
                let mut inner = v.into_host_values()?;
                if inner.len() != 1 {
                    return Err(bad_value("option inner must be one value"));
                }
                Ok(vec![HostValue::Option(Some(Box::new(inner.remove(0))))])
            }
        }
    }
}

macro_rules! host_args_tuple {
    ($($name:ident),+) => {
        impl<$($name: HostArgs),+> HostArgs for ($($name,)+) {
            fn into_host_values(self) -> Result<Vec<HostValue>, Trap> {
                #[allow(non_snake_case)]
                let ($($name,)+) = self;
                let mut out = Vec::new();
                $(
                    out.extend($name.into_host_values()?);
                )+
                Ok(out)
            }
        }
    };
}

host_args_tuple!(A);
host_args_tuple!(A, B);
host_args_tuple!(A, B, C);
host_args_tuple!(A, B, C, D);
host_args_tuple!(A, B, C, D, E);
host_args_tuple!(A, B, C, D, E, F);
host_args_tuple!(A, B, C, D, E, F, G);
host_args_tuple!(A, B, C, D, E, F, G, H);

// ---- HostRet ----

impl HostRet for HostValue {
    fn from_host_value(v: HostValue) -> Result<Self, Trap> {
        Ok(v)
    }
}

impl HostRet for () {
    fn from_host_value(v: HostValue) -> Result<Self, Trap> {
        match v {
            HostValue::Nil => Ok(()),
            _ => Err(bad_value("expected nil result")),
        }
    }
}

impl HostRet for bool {
    fn from_host_value(v: HostValue) -> Result<Self, Trap> {
        match v {
            HostValue::Bool(b) => Ok(b),
            _ => Err(bad_value("expected bool result")),
        }
    }
}

fn ret_int(v: HostValue) -> Result<i128, Trap> {
    match v {
        HostValue::I8(x) => Ok(x as i128),
        HostValue::I16(x) => Ok(x as i128),
        HostValue::I32(x) => Ok(x as i128),
        HostValue::I64(x) => Ok(x as i128),
        HostValue::U8(x) => Ok(x as i128),
        HostValue::U16(x) => Ok(x as i128),
        HostValue::U32(x) => Ok(x as i128),
        HostValue::U64(x) => Ok(x as i128),
        _ => Err(bad_value("expected integer result")),
    }
}

macro_rules! host_ret_signed {
    ($t:ty, $lo:expr, $hi:expr) => {
        impl HostRet for $t {
            fn from_host_value(v: HostValue) -> Result<Self, Trap> {
                let x = ret_int(v)?;
                if x < $lo || x > $hi {
                    return Err(bad_value("integer result out of range"));
                }
                Ok(x as $t)
            }
        }
    };
}

macro_rules! host_ret_unsigned {
    ($t:ty, $hi:expr) => {
        impl HostRet for $t {
            fn from_host_value(v: HostValue) -> Result<Self, Trap> {
                let x = ret_int(v)?;
                if x < 0 || x > $hi {
                    return Err(bad_value("unsigned result out of range"));
                }
                Ok(x as $t)
            }
        }
    };
}

host_ret_signed!(i8, i8::MIN as i128, i8::MAX as i128);
host_ret_signed!(i16, i16::MIN as i128, i16::MAX as i128);
host_ret_signed!(i32, i32::MIN as i128, i32::MAX as i128);
host_ret_signed!(i64, i64::MIN as i128, i64::MAX as i128);
host_ret_unsigned!(u8, u8::MAX as i128);
host_ret_unsigned!(u16, u16::MAX as i128);
host_ret_unsigned!(u32, u32::MAX as i128);
host_ret_unsigned!(u64, u64::MAX as i128);

impl HostRet for f32 {
    fn from_host_value(v: HostValue) -> Result<Self, Trap> {
        match v {
            HostValue::F32(x) => Ok(x),
            HostValue::F64(x) => Ok(x as f32),
            _ => Err(bad_value("expected float result")),
        }
    }
}

impl HostRet for f64 {
    fn from_host_value(v: HostValue) -> Result<Self, Trap> {
        match v {
            HostValue::F64(x) => Ok(x),
            HostValue::F32(x) => Ok(x as f64),
            _ => Err(bad_value("expected float result")),
        }
    }
}

impl HostRet for String {
    fn from_host_value(v: HostValue) -> Result<Self, Trap> {
        match v {
            HostValue::Str(s) => Ok(s),
            _ => Err(bad_value("expected str result")),
        }
    }
}

impl HostRet for Vec<u8> {
    fn from_host_value(v: HostValue) -> Result<Self, Trap> {
        match v {
            HostValue::Bytes(b) => Ok(b),
            _ => Err(bad_value("expected bytes result")),
        }
    }
}

impl HostRet for HostOpaque {
    fn from_host_value(v: HostValue) -> Result<Self, Trap> {
        match v {
            HostValue::Opaque(o) => Ok(o),
            _ => Err(bad_value("expected opaque result")),
        }
    }
}

impl HostRet for Vec<HostValue> {
    fn from_host_value(v: HostValue) -> Result<Self, Trap> {
        match v {
            HostValue::Array(items) | HostValue::Tuple(items) => Ok(items),
            _ => Err(bad_value("expected array result")),
        }
    }
}

impl<T: HostRet> HostRet for Option<T> {
    fn from_host_value(v: HostValue) -> Result<Self, Trap> {
        match v {
            HostValue::Option(None) | HostValue::Nil => Ok(None),
            HostValue::Option(Some(inner)) => Ok(Some(T::from_host_value(*inner)?)),
            _ => Err(bad_value("expected option result")),
        }
    }
}

macro_rules! host_ret_tuple {
    ($($name:ident),+) => {
        impl<$($name: HostRet),+> HostRet for ($($name,)+) {
            fn from_host_value(v: HostValue) -> Result<Self, Trap> {
                match v {
                    HostValue::Tuple(items) | HostValue::Array(items) => {
                        let mut it = items.into_iter();
                        let out = (
                            $(
                                {
                                    let item = it.next().ok_or_else(|| bad_value("tuple result arity mismatch"))?;
                                    $name::from_host_value(item)?
                                },
                            )+
                        );
                        if it.next().is_some() {
                            return Err(bad_value("tuple result arity mismatch"));
                        }
                        Ok(out)
                    }
                    _ => Err(bad_value("expected tuple result")),
                }
            }
        }
    };
}

host_ret_tuple!(A);
host_ret_tuple!(A, B);
host_ret_tuple!(A, B, C);
host_ret_tuple!(A, B, C, D);
host_ret_tuple!(A, B, C, D, E);
host_ret_tuple!(A, B, C, D, E, F);
host_ret_tuple!(A, B, C, D, E, F, G);
host_ret_tuple!(A, B, C, D, E, F, G, H);
