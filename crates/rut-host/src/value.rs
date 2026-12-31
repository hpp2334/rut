//! Concrete host boundary values, the opaque token, traps and the typed
//! `HostArgs`/`HostRet` conversion traits.

use std::fmt;
use std::sync::Arc;

use rut_abi::shape::{
    Shape, TY_BOOLEAN, TY_BYTES, TY_FLOAT32, TY_FLOAT64, TY_INT16, TY_INT32, TY_INT64, TY_INT8,
    TY_NIL, TY_OPAQUE, TY_STRING, TY_UINT16, TY_UINT32, TY_UINT64, TY_UINT8,
};

use rut_abi::packet::TrapPacket;
use rut_abi::refs::{RutArrayHandle, RutBytesHandle, RutMapHandle, RutStringHandle};

use crate::opaque::OpaqueOwner;
use crate::TrapKind;

/// One host-boundary value (encoded into normalized packets by `rut-host`).
#[derive(Clone)]
pub enum HostValue {
    Nil,
    Boolean(bool),
    Int8(i8),
    Int16(i16),
    Int32(i32),
    Int64(i64),
    Uint8(u8),
    Uint16(u16),
    Uint32(u32),
    Uint64(u64),
    Float32(f32),
    Float64(f64),
    String(RutStringHandle),
    Bytes(RutBytesHandle),
    Array(RutArrayHandle<HostValue>),
    Tuple(Vec<HostValue>),
    Map(RutMapHandle<HostValue, HostValue>),
    Option(Option<Box<HostValue>>),
    Opaque(HostOpaque),
}

impl fmt::Debug for HostValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            HostValue::Nil => f.write_str("Nil"),
            HostValue::Boolean(b) => f.debug_tuple("Boolean").field(b).finish(),
            HostValue::Int8(x) => f.debug_tuple("Int8").field(x).finish(),
            HostValue::Int16(x) => f.debug_tuple("Int16").field(x).finish(),
            HostValue::Int32(x) => f.debug_tuple("Int32").field(x).finish(),
            HostValue::Int64(x) => f.debug_tuple("Int64").field(x).finish(),
            HostValue::Uint8(x) => f.debug_tuple("Uint8").field(x).finish(),
            HostValue::Uint16(x) => f.debug_tuple("Uint16").field(x).finish(),
            HostValue::Uint32(x) => f.debug_tuple("Uint32").field(x).finish(),
            HostValue::Uint64(x) => f.debug_tuple("Uint64").field(x).finish(),
            HostValue::Float32(x) => f.debug_tuple("Float32").field(x).finish(),
            HostValue::Float64(x) => f.debug_tuple("Float64").field(x).finish(),
            HostValue::String(s) => f.debug_tuple("String").field(&s.as_str()).finish(),
            HostValue::Bytes(b) => f.debug_tuple("Bytes").field(&b.as_slice()).finish(),
            HostValue::Array(items) => {
                let items: Vec<HostValue> = items.iter().collect();
                f.debug_tuple("Array").field(&items).finish()
            }
            HostValue::Tuple(items) => f.debug_tuple("Tuple").field(items).finish(),
            HostValue::Map(entries) => {
                let entries: Vec<(HostValue, HostValue)> = entries.iter().collect();
                f.debug_tuple("Map").field(&entries).finish()
            }
            HostValue::Option(v) => f.debug_tuple("Option").field(v).finish(),
            HostValue::Opaque(o) => f.debug_tuple("Opaque").field(o).finish(),
        }
    }
}

impl PartialEq for HostValue {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (HostValue::Nil, HostValue::Nil) => true,
            (HostValue::Boolean(a), HostValue::Boolean(b)) => a == b,
            (HostValue::Int8(a), HostValue::Int8(b)) => a == b,
            (HostValue::Int16(a), HostValue::Int16(b)) => a == b,
            (HostValue::Int32(a), HostValue::Int32(b)) => a == b,
            (HostValue::Int64(a), HostValue::Int64(b)) => a == b,
            (HostValue::Uint8(a), HostValue::Uint8(b)) => a == b,
            (HostValue::Uint16(a), HostValue::Uint16(b)) => a == b,
            (HostValue::Uint32(a), HostValue::Uint32(b)) => a == b,
            (HostValue::Uint64(a), HostValue::Uint64(b)) => a == b,
            (HostValue::Float32(a), HostValue::Float32(b)) => a == b,
            (HostValue::Float64(a), HostValue::Float64(b)) => a == b,
            (HostValue::String(a), HostValue::String(b)) => a == b,
            (HostValue::Bytes(a), HostValue::Bytes(b)) => a == b,
            (HostValue::Array(a), HostValue::Array(b)) => {
                a.len() == b.len() && a.iter().zip(b.iter()).all(|(x, y)| x == y)
            }
            (HostValue::Tuple(a), HostValue::Tuple(b)) => a == b,
            (HostValue::Map(a), HostValue::Map(b)) => {
                a.len() == b.len()
                    && a.iter()
                        .zip(b.iter())
                        .all(|((ak, av), (bk, bv))| ak == bk && av == bv)
            }
            (HostValue::Option(a), HostValue::Option(b)) => a == b,
            (HostValue::Opaque(a), HostValue::Opaque(b)) => {
                a.handle == b.handle && a.generation == b.generation
            }
            _ => false,
        }
    }
}

/// A host opaque token: one OpaqueTable ref, generation-checked against reset.
pub struct HostOpaque {
    pub(crate) handle: u32,
    pub(crate) generation: u64,
    pub(crate) owner: Arc<OpaqueOwner>,
}

impl HostOpaque {
    /// Mint an in-process Rust payload into the one shared opaque table behind
    /// the same allocation sequence/generation as provider-local handles.
    pub fn new<T: Send + Sync + 'static>(value: T) -> HostOpaque {
        let table = crate::opaque::shared_opaque_table();
        let payload: Arc<dyn std::any::Any + Send + Sync> = Arc::new(value);
        let (generation, handle) = {
            let mut t = table.lock().unwrap();
            let generation = t.generation;
            let handle = t.mint_payload(payload);
            (generation, handle)
        };
        HostOpaque {
            handle,
            generation,
            owner: Arc::new(OpaqueOwner { table }),
        }
    }

    /// A null opaque placeholder (`opaque(nil)`), owned by the one shared
    /// opaque table.
    pub fn nil() -> HostOpaque {
        HostOpaque {
            handle: 0,
            generation: 0,
            owner: Arc::new(OpaqueOwner {
                table: crate::opaque::shared_opaque_table(),
            }),
        }
    }

    /// True when this token is the null opaque placeholder.
    pub fn is_nil(&self) -> bool {
        self.handle == 0
    }

    /// Read the in-process Rust payload, preserving its concrete type.
    pub fn downcast<T: Send + Sync + 'static>(&self) -> Result<Arc<T>, Trap> {
        let payload = {
            let table = self.owner.table.lock().unwrap();
            table.payload(self.generation, self.handle)?
        };
        payload.downcast::<T>().map_err(|_| {
            Trap::new(
                TrapKind::Invalid,
                format!("host opaque payload is not {}", std::any::type_name::<T>()),
            )
        })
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

/// A trap's primary source site.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrapSite {
    pub module: String,
    pub span_start: u32,
    pub span_end: u32,
    pub line: u32,
    pub column: u32,
}

/// One trap call-stack frame.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrapFrame {
    pub module: String,
    pub line: u32,
    pub column: u32,
}

/// A host trap / fault record, filled from runtime trap packets.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Trap {
    pub kind: TrapKind,
    pub message: String,
    pub site: Option<TrapSite>,
    pub frames: Vec<TrapFrame>,
    pub truncated: bool,
}

impl Trap {
    pub fn new(kind: TrapKind, message: impl Into<String>) -> Trap {
        Trap {
            kind,
            message: message.into(),
            site: None,
            frames: Vec::new(),
            truncated: false,
        }
    }

    pub fn from_packet(packet: &TrapPacket<'_>) -> Trap {
        let site = packet.site().map(|s| TrapSite {
            module: String::from_utf8_lossy(s.module).into_owned(),
            span_start: s.span_start,
            span_end: s.span_end,
            line: s.line,
            column: s.column,
        });
        let frames = packet
            .frames()
            .map(|f| TrapFrame {
                module: String::from_utf8_lossy(f.module).into_owned(),
                line: f.line,
                column: f.column,
            })
            .collect();
        Trap {
            kind: packet.kind(),
            message: String::from_utf8_lossy(packet.message()).into_owned(),
            site,
            frames,
            truncated: packet.truncated(),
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

/// Typed arguments for `HostEngine::call_offer` and Rust provider handlers.
pub trait HostArgs: Sized {
    fn into_host_values(self) -> Result<Vec<HostValue>, Trap>;

    /// Decode a row's argument values into this handler argument type.
    fn from_host_values(values: Vec<HostValue>) -> Result<Self, Trap>;

    #[doc(hidden)]
    fn from_host_arg_value(v: HostValue) -> Result<Self, Trap>;
}

/// Typed result of `HostEngine::call_offer` and Rust provider handlers.
pub trait HostRet: Sized {
    fn from_host_value(v: HostValue) -> Result<Self, Trap>;

    /// Encode this Rust result into its crossing host value.
    fn into_host_value(self) -> Result<HostValue, Trap>;
}

/// Canonical crossing shape for a Rust host value type.
pub trait HostShape {
    /// Shape of one crossing value of this Rust type.
    fn host_shape() -> Shape;

    /// Row-parameter shapes contributed by a handler arguments type: a tuple
    /// contributes one shape per element, `()` contributes none, and every
    /// other type contributes its single value shape.
    fn host_param_shapes() -> Vec<Shape> {
        vec![Self::host_shape()]
    }
}

/// Crossing-element (and tuple-of-elements) marker usable inside `Option<T>`:
/// `?T` is one level deep and never options `nil` or a tuple containing `?`.
#[doc(hidden)]
pub trait HostOptInner: HostShape {}

fn bad_value(msg: impl Into<String>) -> Trap {
    Trap::new(TrapKind::Invalid, msg)
}

fn single_arg(values: Vec<HostValue>) -> Result<HostValue, Trap> {
    let mut it = values.into_iter();
    let v = it
        .next()
        .ok_or_else(|| bad_value("missing host argument value"))?;
    if it.next().is_some() {
        return Err(bad_value("too many host argument values"));
    }
    Ok(v)
}

macro_rules! host_shape_elem {
    ($t:ty, $ty:ident) => {
        impl HostShape for $t {
            fn host_shape() -> Shape {
                Shape::elem($ty)
            }
        }
        impl HostOptInner for $t {}
    };
}

host_shape_elem!(bool, TY_BOOLEAN);
host_shape_elem!(i8, TY_INT8);
host_shape_elem!(i16, TY_INT16);
host_shape_elem!(i32, TY_INT32);
host_shape_elem!(i64, TY_INT64);
host_shape_elem!(u8, TY_UINT8);
host_shape_elem!(u16, TY_UINT16);
host_shape_elem!(u32, TY_UINT32);
host_shape_elem!(u64, TY_UINT64);
host_shape_elem!(f32, TY_FLOAT32);
host_shape_elem!(f64, TY_FLOAT64);
host_shape_elem!(RutStringHandle, TY_STRING);
host_shape_elem!(RutBytesHandle, TY_BYTES);
host_shape_elem!(HostOpaque, TY_OPAQUE);

impl<T: HostShape> HostShape for RutArrayHandle<T> {
    fn host_shape() -> Shape {
        Shape::array(T::host_shape())
    }
}

impl<T: HostShape> HostOptInner for RutArrayHandle<T> {}

impl<K: HostShape, V: HostShape> HostShape for RutMapHandle<K, V> {
    fn host_shape() -> Shape {
        Shape::map(K::host_shape(), V::host_shape())
    }
}

impl<K: HostShape, V: HostShape> HostOptInner for RutMapHandle<K, V> {}

impl HostShape for () {
    fn host_shape() -> Shape {
        Shape::elem(TY_NIL)
    }

    fn host_param_shapes() -> Vec<Shape> {
        Vec::new()
    }
}

impl<T: HostOptInner> HostShape for Option<T> {
    fn host_shape() -> Shape {
        Shape::opt(T::host_shape())
    }
}

macro_rules! host_shape_tuple {
    ($($name:ident),+) => {
        impl<$($name: HostShape),+> HostShape for ($($name,)+) {
            fn host_shape() -> Shape {
                Shape::tuple(&[$($name::host_shape()),+])
            }

            fn host_param_shapes() -> Vec<Shape> {
                vec![$($name::host_shape()),+]
            }
        }
        impl<$($name: HostOptInner),+> HostOptInner for ($($name,)+) {}
    };
}

host_shape_tuple!(A);
host_shape_tuple!(A, B);
host_shape_tuple!(A, B, C);
host_shape_tuple!(A, B, C, D);
host_shape_tuple!(A, B, C, D, E);
host_shape_tuple!(A, B, C, D, E, F);
host_shape_tuple!(A, B, C, D, E, F, G);
host_shape_tuple!(A, B, C, D, E, F, G, H);

macro_rules! host_args_scalar {
    ($t:ty, $variant:ident) => {
        impl HostArgs for $t {
            fn into_host_values(self) -> Result<Vec<HostValue>, Trap> {
                Ok(vec![HostValue::$variant(self)])
            }

            fn from_host_values(values: Vec<HostValue>) -> Result<Self, Trap> {
                Self::from_host_arg_value(single_arg(values)?)
            }

            fn from_host_arg_value(v: HostValue) -> Result<Self, Trap> {
                <$t as HostRet>::from_host_value(v)
            }
        }
    };
}

host_args_scalar!(bool, Boolean);
host_args_scalar!(i8, Int8);
host_args_scalar!(i16, Int16);
host_args_scalar!(i32, Int32);
host_args_scalar!(i64, Int64);
host_args_scalar!(u8, Uint8);
host_args_scalar!(u16, Uint16);
host_args_scalar!(u32, Uint32);
host_args_scalar!(u64, Uint64);
host_args_scalar!(f32, Float32);
host_args_scalar!(f64, Float64);
host_args_scalar!(RutStringHandle, String);
host_args_scalar!(RutBytesHandle, Bytes);
host_args_scalar!(HostOpaque, Opaque);

impl HostArgs for () {
    fn into_host_values(self) -> Result<Vec<HostValue>, Trap> {
        Ok(Vec::new())
    }

    fn from_host_values(values: Vec<HostValue>) -> Result<Self, Trap> {
        if values.is_empty() {
            Ok(())
        } else {
            Err(bad_value("expected no host arguments"))
        }
    }

    fn from_host_arg_value(v: HostValue) -> Result<Self, Trap> {
        match v {
            HostValue::Nil => Ok(()),
            _ => Err(bad_value("expected nil argument")),
        }
    }
}

impl HostArgs for HostValue {
    fn into_host_values(self) -> Result<Vec<HostValue>, Trap> {
        Ok(vec![self])
    }

    fn from_host_values(values: Vec<HostValue>) -> Result<Self, Trap> {
        single_arg(values)
    }

    fn from_host_arg_value(v: HostValue) -> Result<Self, Trap> {
        Ok(v)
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

    fn from_host_values(values: Vec<HostValue>) -> Result<Self, Trap> {
        Self::from_host_arg_value(single_arg(values)?)
    }

    fn from_host_arg_value(v: HostValue) -> Result<Self, Trap> {
        match v {
            HostValue::Option(None) | HostValue::Nil => Ok(None),
            HostValue::Option(Some(inner)) => Ok(Some(T::from_host_arg_value(*inner)?)),
            _ => Err(bad_value("expected option argument")),
        }
    }
}

impl<T: HostArgs + Clone> HostArgs for RutArrayHandle<T> {
    fn into_host_values(self) -> Result<Vec<HostValue>, Trap> {
        let mut items = Vec::with_capacity(self.len());
        for item in self.iter() {
            let mut values = item.into_host_values()?;
            if values.len() != 1 {
                return Err(bad_value("array element must be one value"));
            }
            items.push(values.remove(0));
        }
        Ok(vec![HostValue::Array(RutArrayHandle::from_vec(items))])
    }

    fn from_host_values(values: Vec<HostValue>) -> Result<Self, Trap> {
        Self::from_host_arg_value(single_arg(values)?)
    }

    fn from_host_arg_value(v: HostValue) -> Result<Self, Trap> {
        match v {
            HostValue::Array(items) => {
                let mut out = Vec::with_capacity(items.len());
                for item in items.iter() {
                    out.push(T::from_host_arg_value(item)?);
                }
                Ok(RutArrayHandle::from_vec(out))
            }
            _ => Err(bad_value("expected array argument")),
        }
    }
}

impl<K, V> HostArgs for RutMapHandle<K, V>
where
    K: HostArgs + PartialEq + Clone,
    V: HostArgs + Clone,
{
    fn into_host_values(self) -> Result<Vec<HostValue>, Trap> {
        let mut entries = Vec::with_capacity(self.len());
        for (key, value) in self.iter() {
            let mut keys = key.into_host_values()?;
            if keys.len() != 1 {
                return Err(bad_value("map key must be one value"));
            }
            let mut values = value.into_host_values()?;
            if values.len() != 1 {
                return Err(bad_value("map value must be one value"));
            }
            entries.push((keys.remove(0), values.remove(0)));
        }
        Ok(vec![HostValue::Map(RutMapHandle::from_entries(entries))])
    }

    fn from_host_values(values: Vec<HostValue>) -> Result<Self, Trap> {
        Self::from_host_arg_value(single_arg(values)?)
    }

    fn from_host_arg_value(v: HostValue) -> Result<Self, Trap> {
        match v {
            HostValue::Map(entries) => {
                let mut out = Vec::with_capacity(entries.len());
                for (key, value) in entries.iter() {
                    out.push((K::from_host_arg_value(key)?, V::from_host_arg_value(value)?));
                }
                Ok(RutMapHandle::from_entries(out))
            }
            _ => Err(bad_value("expected map argument")),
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

            fn from_host_values(values: Vec<HostValue>) -> Result<Self, Trap> {
                let mut it = values.into_iter();
                #[allow(non_snake_case)]
                let ($($name,)+) = (
                    $(
                        {
                            let value = it
                                .next()
                                .ok_or_else(|| bad_value("missing host argument value"))?;
                            <$name as HostArgs>::from_host_arg_value(value)?
                        },
                    )+
                );
                if it.next().is_some() {
                    return Err(bad_value("too many host argument values"));
                }
                Ok(($($name,)+))
            }

            fn from_host_arg_value(v: HostValue) -> Result<Self, Trap> {
                let items = match v {
                    HostValue::Tuple(items) => items,
                    _ => return Err(bad_value("expected tuple argument")),
                };
                let mut it = items.into_iter();
                #[allow(non_snake_case)]
                let ($($name,)+) = (
                    $(
                        {
                            let item = it
                                .next()
                                .ok_or_else(|| bad_value("tuple argument arity mismatch"))?;
                            <$name as HostArgs>::from_host_arg_value(item)?
                        },
                    )+
                );
                if it.next().is_some() {
                    return Err(bad_value("tuple argument arity mismatch"));
                }
                Ok(($($name,)+))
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

    fn into_host_value(self) -> Result<HostValue, Trap> {
        Ok(self)
    }
}

impl HostRet for () {
    fn from_host_value(v: HostValue) -> Result<Self, Trap> {
        match v {
            HostValue::Nil => Ok(()),
            _ => Err(bad_value("expected nil result")),
        }
    }

    fn into_host_value(self) -> Result<HostValue, Trap> {
        Ok(HostValue::Nil)
    }
}

impl HostRet for bool {
    fn from_host_value(v: HostValue) -> Result<Self, Trap> {
        match v {
            HostValue::Boolean(b) => Ok(b),
            _ => Err(bad_value("expected boolean result")),
        }
    }

    fn into_host_value(self) -> Result<HostValue, Trap> {
        Ok(HostValue::Boolean(self))
    }
}

fn ret_int(v: HostValue, expected: &str) -> Result<i128, Trap> {
    match v {
        HostValue::Int8(x) => Ok(x as i128),
        HostValue::Int16(x) => Ok(x as i128),
        HostValue::Int32(x) => Ok(x as i128),
        HostValue::Int64(x) => Ok(x as i128),
        HostValue::Uint8(x) => Ok(x as i128),
        HostValue::Uint16(x) => Ok(x as i128),
        HostValue::Uint32(x) => Ok(x as i128),
        HostValue::Uint64(x) => Ok(x as i128),
        _ => Err(bad_value(format!("expected {expected} result"))),
    }
}

macro_rules! host_ret_signed {
    ($t:ty, $variant:ident, $expected:literal, $lo:expr, $hi:expr) => {
        impl HostRet for $t {
            fn from_host_value(v: HostValue) -> Result<Self, Trap> {
                let x = ret_int(v, $expected)?;
                if x < $lo || x > $hi {
                    return Err(bad_value(format!("{} result out of range", $expected)));
                }
                Ok(x as $t)
            }

            fn into_host_value(self) -> Result<HostValue, Trap> {
                Ok(HostValue::$variant(self))
            }
        }
    };
}

macro_rules! host_ret_unsigned {
    ($t:ty, $variant:ident, $expected:literal, $hi:expr) => {
        impl HostRet for $t {
            fn from_host_value(v: HostValue) -> Result<Self, Trap> {
                let x = ret_int(v, $expected)?;
                if x < 0 || x > $hi {
                    return Err(bad_value(format!("{} result out of range", $expected)));
                }
                Ok(x as $t)
            }

            fn into_host_value(self) -> Result<HostValue, Trap> {
                Ok(HostValue::$variant(self))
            }
        }
    };
}

host_ret_signed!(i8, Int8, "int8", i8::MIN as i128, i8::MAX as i128);
host_ret_signed!(i16, Int16, "int16", i16::MIN as i128, i16::MAX as i128);
host_ret_signed!(i32, Int32, "int32", i32::MIN as i128, i32::MAX as i128);
host_ret_signed!(i64, Int64, "int64", i64::MIN as i128, i64::MAX as i128);
host_ret_unsigned!(u8, Uint8, "uint8", u8::MAX as i128);
host_ret_unsigned!(u16, Uint16, "uint16", u16::MAX as i128);
host_ret_unsigned!(u32, Uint32, "uint32", u32::MAX as i128);
host_ret_unsigned!(u64, Uint64, "uint64", u64::MAX as i128);

impl HostRet for f32 {
    fn from_host_value(v: HostValue) -> Result<Self, Trap> {
        match v {
            HostValue::Float32(x) => Ok(x),
            HostValue::Float64(x) => Ok(x as f32),
            _ => Err(bad_value("expected float32 result")),
        }
    }

    fn into_host_value(self) -> Result<HostValue, Trap> {
        Ok(HostValue::Float32(self))
    }
}

impl HostRet for f64 {
    fn from_host_value(v: HostValue) -> Result<Self, Trap> {
        match v {
            HostValue::Float64(x) => Ok(x),
            HostValue::Float32(x) => Ok(x as f64),
            _ => Err(bad_value("expected float64 result")),
        }
    }

    fn into_host_value(self) -> Result<HostValue, Trap> {
        Ok(HostValue::Float64(self))
    }
}

impl HostRet for RutStringHandle {
    fn from_host_value(v: HostValue) -> Result<Self, Trap> {
        match v {
            HostValue::String(s) => Ok(s),
            _ => Err(bad_value("expected string result")),
        }
    }

    fn into_host_value(self) -> Result<HostValue, Trap> {
        Ok(HostValue::String(self))
    }
}

impl HostRet for RutBytesHandle {
    fn from_host_value(v: HostValue) -> Result<Self, Trap> {
        match v {
            HostValue::Bytes(b) => Ok(b),
            _ => Err(bad_value("expected bytes result")),
        }
    }

    fn into_host_value(self) -> Result<HostValue, Trap> {
        Ok(HostValue::Bytes(self))
    }
}

impl HostRet for HostOpaque {
    fn from_host_value(v: HostValue) -> Result<Self, Trap> {
        match v {
            HostValue::Opaque(o) => Ok(o),
            _ => Err(bad_value("expected opaque result")),
        }
    }

    fn into_host_value(self) -> Result<HostValue, Trap> {
        Ok(HostValue::Opaque(self))
    }
}

impl<T: HostRet + Clone> HostRet for RutArrayHandle<T> {
    fn from_host_value(v: HostValue) -> Result<Self, Trap> {
        match v {
            HostValue::Array(items) => {
                let mut out = Vec::with_capacity(items.len());
                for item in items.iter() {
                    out.push(T::from_host_value(item)?);
                }
                Ok(RutArrayHandle::from_vec(out))
            }
            _ => Err(bad_value("expected array result")),
        }
    }

    fn into_host_value(self) -> Result<HostValue, Trap> {
        let mut items = Vec::with_capacity(self.len());
        for item in self.iter() {
            items.push(item.into_host_value()?);
        }
        Ok(HostValue::Array(RutArrayHandle::from_vec(items)))
    }
}

impl<K, V> HostRet for RutMapHandle<K, V>
where
    K: HostRet + PartialEq + Clone,
    V: HostRet + Clone,
{
    fn from_host_value(v: HostValue) -> Result<Self, Trap> {
        match v {
            HostValue::Map(entries) => {
                let mut out = Vec::with_capacity(entries.len());
                for (key, value) in entries.iter() {
                    out.push((K::from_host_value(key)?, V::from_host_value(value)?));
                }
                Ok(RutMapHandle::from_entries(out))
            }
            _ => Err(bad_value("expected map result")),
        }
    }

    fn into_host_value(self) -> Result<HostValue, Trap> {
        let mut entries = Vec::with_capacity(self.len());
        for (key, value) in self.iter() {
            entries.push((key.into_host_value()?, value.into_host_value()?));
        }
        Ok(HostValue::Map(RutMapHandle::from_entries(entries)))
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

    fn into_host_value(self) -> Result<HostValue, Trap> {
        match self {
            None => Ok(HostValue::Option(None)),
            Some(v) => Ok(HostValue::Option(Some(Box::new(v.into_host_value()?)))),
        }
    }
}

macro_rules! host_ret_tuple {
    ($($name:ident),+) => {
        impl<$($name: HostRet),+> HostRet for ($($name,)+) {
            fn from_host_value(v: HostValue) -> Result<Self, Trap> {
                match v {
                    HostValue::Tuple(items) => {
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

            fn into_host_value(self) -> Result<HostValue, Trap> {
                #[allow(non_snake_case)]
                let ($($name,)+) = self;
                let mut items = Vec::new();
                $(
                    items.push($name.into_host_value()?);
                )+
                Ok(HostValue::Tuple(items))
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
