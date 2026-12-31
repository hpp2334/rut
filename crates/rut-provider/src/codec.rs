//! Shape-driven provider payload codec: raw provider payloads encode opaque
//! handles inline as little-endian u32 local handles (the provider result-block
//! grammar). The host's normalized packets use the same field order but list
//! opaque handles in `opaque_refs` and omit payload bytes for them.
//!
//! Supported row-wire shapes are scalars (`boolean`, `int8`..`int64`,
//! `uint8`..`uint64`, `float32`/`float64`), `string`, `bytes`, `opaque`, `[T]`,
//! `map<K, V>`, `()`, `Option<T>` (from `?T` / `Option<T>` in the SDK grammar)
//! and tuples of 1-8 elements; `Wire for Option<T>` maps to `Shape::opt`.
//!
//! `string` and `bytes` decode to shared `RutStringHandle`/`RutBytesHandle`
//! views over the cursor's Rc-backed buffer — no per-value copy. A handle
//! decoded from a cursor keeps that shared backing alive after the cursor drops.

use std::marker::PhantomData;

use rut_abi::refs::{RutArrayHandle, RutBytesHandle, RutMapHandle, RutStringHandle};
use rut_abi::shape::{
    Shape, TY_BOOLEAN, TY_BYTES, TY_FLOAT32, TY_FLOAT64, TY_INT16, TY_INT32, TY_INT64, TY_INT8,
    TY_NIL, TY_OPAQUE, TY_STRING, TY_UINT16, TY_UINT32, TY_UINT64, TY_UINT8,
};

use crate::{Opaque, Trap};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ty {
    Nil,
    Bool,
    I8,
    I16,
    I32,
    I64,
    U8,
    U16,
    U32,
    U64,
    F32,
    F64,
    Str,
    Bytes,
    Opaque,
    Opt(Box<Ty>),
    Tuple(Vec<Ty>),
    Array(Box<Ty>),
    Map(Box<Ty>, Box<Ty>),
}

fn is_map_key_ty(ty: &Ty) -> bool {
    matches!(
        ty,
        Ty::Bool
            | Ty::I8
            | Ty::I16
            | Ty::I32
            | Ty::I64
            | Ty::U8
            | Ty::U16
            | Ty::U32
            | Ty::U64
            | Ty::Str
            | Ty::Bytes
    )
}

/// Parse one host shape into its type tree. `Future` is answer-only and is
/// rejected for provider payloads.
pub fn parse_shape(shape: &Shape) -> Result<Ty, Trap> {
    let nodes = shape.nodes();
    let mut at = 0usize;
    let ty = parse_ty(nodes, &mut at)?;
    if at != nodes.len() {
        return Err(Trap::new(
            rut_abi::TrapKind::Invalid,
            "trailing nodes in host shape",
        ));
    }
    Ok(ty)
}

fn parse_ty(nodes: &[rut_abi::shape::Node], at: &mut usize) -> Result<Ty, Trap> {
    use rut_abi::shape::Node;
    let node = nodes
        .get(*at)
        .ok_or_else(|| Trap::new(rut_abi::TrapKind::Invalid, "truncated host shape"))?;
    *at += 1;
    match node {
        Node::Elem(id) => Ok(match *id {
            TY_NIL => Ty::Nil,
            TY_BOOLEAN => Ty::Bool,
            TY_INT8 => Ty::I8,
            TY_INT16 => Ty::I16,
            TY_INT32 => Ty::I32,
            TY_INT64 => Ty::I64,
            TY_UINT8 => Ty::U8,
            TY_UINT16 => Ty::U16,
            TY_UINT32 => Ty::U32,
            TY_UINT64 => Ty::U64,
            TY_FLOAT32 => Ty::F32,
            TY_FLOAT64 => Ty::F64,
            TY_STRING => Ty::Str,
            TY_BYTES => Ty::Bytes,
            TY_OPAQUE => Ty::Opaque,
            _ => {
                return Err(Trap::new(
                    rut_abi::TrapKind::Invalid,
                    "unsupported shape leaf",
                ))
            }
        }),
        Node::Opt => Ok(Ty::Opt(Box::new(parse_ty(nodes, at)?))),
        Node::Tuple(n) => {
            let mut parts = Vec::with_capacity(*n as usize);
            for _ in 0..*n {
                parts.push(parse_ty(nodes, at)?);
            }
            Ok(Ty::Tuple(parts))
        }
        Node::Array => Ok(Ty::Array(Box::new(parse_ty(nodes, at)?))),
        Node::Map => {
            let key = parse_ty(nodes, at)?;
            if !is_map_key_ty(&key) {
                return Err(Trap::new(
                    rut_abi::TrapKind::Invalid,
                    "map key shape is not an admitted key type",
                ));
            }
            let value = parse_ty(nodes, at)?;
            Ok(Ty::Map(Box::new(key), Box::new(value)))
        }
        Node::Future => Err(Trap::new(
            rut_abi::TrapKind::Invalid,
            "Future is answer-only, not a provider payload shape",
        )),
    }
}

/// Owned shared-backing payload cursor. `new` copies a borrowed slice once
/// into the shared backing buffer; `from_vec` takes an owned provider args
/// buffer without copying. Decoded `string`/`bytes` views borrow the same
/// backing via the handle's `Rc`.
pub struct Cursor<'a> {
    backing: RutBytesHandle,
    pos: usize,
    _marker: PhantomData<&'a [u8]>,
}

impl<'a> Cursor<'a> {
    pub fn new(bytes: &[u8]) -> Cursor<'a> {
        Cursor {
            backing: RutBytesHandle::from(bytes),
            pos: 0,
            _marker: PhantomData,
        }
    }

    pub fn from_vec(bytes: Vec<u8>) -> Cursor<'a> {
        Cursor {
            backing: RutBytesHandle::from(bytes),
            pos: 0,
            _marker: PhantomData,
        }
    }

    pub fn finish(&self) -> Result<(), Trap> {
        if self.pos == self.backing.len() {
            Ok(())
        } else {
            Err(Trap::new(
                rut_abi::TrapKind::Invalid,
                "trailing bytes in provider payload",
            ))
        }
    }

    pub fn remaining(&self) -> usize {
        self.backing.len().saturating_sub(self.pos)
    }

    pub fn take(&mut self, n: usize) -> Result<&[u8], Trap> {
        let start = self.pos;
        let end = self
            .pos
            .checked_add(n)
            .ok_or_else(|| Trap::new(rut_abi::TrapKind::Invalid, "payload length overflow"))?;
        if end > self.backing.len() {
            return Err(Trap::new(
                rut_abi::TrapKind::Invalid,
                "truncated provider payload",
            ));
        }
        self.pos = end;
        Ok(&self.backing.as_slice()[start..end])
    }

    /// Take `n` bytes as a zero-copy shared handle over this cursor's backing.
    pub fn bytes_view(&mut self, n: usize) -> Result<RutBytesHandle, Trap> {
        let start = self.pos;
        let end = self
            .pos
            .checked_add(n)
            .ok_or_else(|| Trap::new(rut_abi::TrapKind::Invalid, "payload length overflow"))?;
        if end > self.backing.len() {
            return Err(Trap::new(
                rut_abi::TrapKind::Invalid,
                "truncated provider payload",
            ));
        }
        self.pos = end;
        Ok(self.backing.slice(start, end))
    }

    /// Take `n` bytes as a zero-copy UTF-8 shared handle over this cursor's
    /// backing. Invalid UTF-8 is rejected as `TrapKind::Invalid`.
    pub fn str_view(&mut self, n: usize) -> Result<RutStringHandle, Trap> {
        let bytes = self.bytes_view(n)?;
        RutStringHandle::from_bytes(bytes).map_err(|_| invalid("invalid utf-8 string"))
    }

    pub fn u8(&mut self) -> Result<u8, Trap> {
        Ok(self.take(1)?[0])
    }

    pub fn u32(&mut self) -> Result<u32, Trap> {
        let s = self.take(4)?;
        Ok(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
    }

    pub fn u64(&mut self) -> Result<u64, Trap> {
        let s = self.take(8)?;
        Ok(u64::from_le_bytes([
            s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7],
        ]))
    }
}

fn invalid(msg: &str) -> Trap {
    Trap::new(rut_abi::TrapKind::Invalid, msg)
}

fn bool_byte(v: bool, out: &mut Vec<u8>) {
    out.push(if v { 1 } else { 0 });
}

fn bool_from(b: u8) -> Result<bool, Trap> {
    match b {
        0 => Ok(false),
        1 => Ok(true),
        _ => Err(invalid("invalid bool byte")),
    }
}

fn str_bytes(s: &str, out: &mut Vec<u8>) {
    out.extend_from_slice(&(s.len() as u32).to_le_bytes());
    out.extend_from_slice(s.as_bytes());
}

fn bytes_value(b: &[u8], out: &mut Vec<u8>) {
    out.extend_from_slice(&(b.len() as u32).to_le_bytes());
    out.extend_from_slice(b);
}

fn read_len(c: &mut Cursor<'_>) -> Result<usize, Trap> {
    let n = c.u32()? as usize;
    if n > 256 * 1024 * 1024 {
        return Err(invalid("payload value length exceeds cap"));
    }
    Ok(n)
}

/// Wire conversion trait for Rust values crossing a provider row.
pub trait Wire: Sized {
    fn shape() -> Shape;
    fn decode(c: &mut Cursor<'_>) -> Result<Self, Trap>;
    fn encode(&self, out: &mut Vec<u8>);
}

impl Wire for () {
    fn shape() -> Shape {
        Shape::nil()
    }
    fn decode(_c: &mut Cursor<'_>) -> Result<Self, Trap> {
        Ok(())
    }
    fn encode(&self, _out: &mut Vec<u8>) {}
}

macro_rules! wire_int {
    ($t:ty, $shape:ident, $read:ident, $len:literal, $signed:ident) => {
        impl Wire for $t {
            fn shape() -> Shape {
                Shape::elem($shape)
            }
            fn decode(c: &mut Cursor<'_>) -> Result<Self, Trap> {
                let s = c.take($len)?;
                let mut b = [0u8; $len];
                b.copy_from_slice(s);
                Ok(<$t>::$read(b))
            }
            fn encode(&self, out: &mut Vec<u8>) {
                out.extend_from_slice(&self.to_le_bytes());
            }
        }
    };
}

wire_int!(i8, TY_INT8, from_le_bytes, 1, signed);
wire_int!(i16, TY_INT16, from_le_bytes, 2, signed);
wire_int!(i32, TY_INT32, from_le_bytes, 4, signed);
wire_int!(i64, TY_INT64, from_le_bytes, 8, signed);
wire_int!(u8, TY_UINT8, from_le_bytes, 1, signed);
wire_int!(u16, TY_UINT16, from_le_bytes, 2, signed);
wire_int!(u32, TY_UINT32, from_le_bytes, 4, signed);
wire_int!(u64, TY_UINT64, from_le_bytes, 8, signed);
wire_int!(f32, TY_FLOAT32, from_le_bytes, 4, signed);
wire_int!(f64, TY_FLOAT64, from_le_bytes, 8, signed);

impl Wire for bool {
    fn shape() -> Shape {
        Shape::elem(TY_BOOLEAN)
    }
    fn decode(c: &mut Cursor<'_>) -> Result<Self, Trap> {
        bool_from(c.u8()?)
    }
    fn encode(&self, out: &mut Vec<u8>) {
        bool_byte(*self, out);
    }
}

impl Wire for RutStringHandle {
    fn shape() -> Shape {
        Shape::elem(TY_STRING)
    }
    fn decode(c: &mut Cursor<'_>) -> Result<Self, Trap> {
        let n = read_len(c)?;
        c.str_view(n)
    }
    fn encode(&self, out: &mut Vec<u8>) {
        str_bytes(self.as_str(), out);
    }
}

impl Wire for RutBytesHandle {
    fn shape() -> Shape {
        Shape::elem(TY_BYTES)
    }
    fn decode(c: &mut Cursor<'_>) -> Result<Self, Trap> {
        let n = read_len(c)?;
        c.bytes_view(n)
    }
    fn encode(&self, out: &mut Vec<u8>) {
        bytes_value(self.as_slice(), out);
    }
}

impl Wire for Opaque {
    fn shape() -> Shape {
        Shape::elem(TY_OPAQUE)
    }
    fn decode(c: &mut Cursor<'_>) -> Result<Self, Trap> {
        Ok(Opaque(c.u32()?))
    }
    fn encode(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(&self.0.to_le_bytes());
    }
}

impl<T: Wire> Wire for Option<T> {
    fn shape() -> Shape {
        Shape::opt(T::shape())
    }
    fn decode(c: &mut Cursor<'_>) -> Result<Self, Trap> {
        match c.u8()? {
            0 => Ok(None),
            1 => Ok(Some(T::decode(c)?)),
            _ => Err(invalid("invalid option tag")),
        }
    }
    fn encode(&self, out: &mut Vec<u8>) {
        match self {
            None => out.push(0),
            Some(v) => {
                out.push(1);
                v.encode(out);
            }
        }
    }
}

impl<T: Wire + Clone> Wire for RutArrayHandle<T> {
    fn shape() -> Shape {
        Shape::array(T::shape())
    }
    fn decode(c: &mut Cursor<'_>) -> Result<Self, Trap> {
        let n = read_len(c)?;
        if n > c.remaining().saturating_add(1) && n > (1 << 20) {
            return Err(invalid("array length exceeds payload"));
        }
        let mut items = Vec::with_capacity(n.min(1024));
        for _ in 0..n {
            items.push(T::decode(c)?);
        }
        Ok(RutArrayHandle::from_vec(items))
    }
    fn encode(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(&(self.len() as u32).to_le_bytes());
        for item in self.iter() {
            item.encode(out);
        }
    }
}

impl<K, V> Wire for RutMapHandle<K, V>
where
    K: Wire + PartialEq + Clone,
    V: Wire + Clone,
{
    fn shape() -> Shape {
        Shape::map(K::shape(), V::shape())
    }
    fn decode(c: &mut Cursor<'_>) -> Result<Self, Trap> {
        let n = read_len(c)?;
        if n > c.remaining() {
            return Err(invalid("map length exceeds payload"));
        }
        let mut entries = Vec::with_capacity(n.min(1024));
        for _ in 0..n {
            entries.push((K::decode(c)?, V::decode(c)?));
        }
        Ok(RutMapHandle::from_entries(entries))
    }
    fn encode(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(&(self.len() as u32).to_le_bytes());
        for (key, value) in self.iter() {
            key.encode(out);
            value.encode(out);
        }
    }
}

macro_rules! wire_tuple {
    ($($name:ident),+) => {
        impl<$($name: Wire),+> Wire for ($($name,)+) {
            fn shape() -> Shape {
                Shape::tuple(&[$($name::shape()),+])
            }
            fn decode(c: &mut Cursor<'_>) -> Result<Self, Trap> {
                let n = c.u32()? as usize;
                if n != [$(stringify!($name)),+].len() {
                    return Err(invalid("tuple arity mismatch"));
                }
                Ok(($($name::decode(c)?,)+))
            }
            fn encode(&self, out: &mut Vec<u8>) {
                #[allow(non_snake_case)]
                let ($($name,)+) = self;
                out.extend_from_slice(&([$(stringify!($name)),+].len() as u32).to_le_bytes());
                $($name.encode(out);)+
            }
        }
    };
}

wire_tuple!(A);
wire_tuple!(A, B);
wire_tuple!(A, B, C);
wire_tuple!(A, B, C, D);
wire_tuple!(A, B, C, D, E);
wire_tuple!(A, B, C, D, E, F);
wire_tuple!(A, B, C, D, E, F, G);
wire_tuple!(A, B, C, D, E, F, G, H);

// Re-export the parsed-type encoder/decoder for host-side unit tests and SDK
// internal use; the host crate has the normalized-packet variant.
pub fn encode_ty(ty: &Ty, value: &Decoded, out: &mut Vec<u8>) -> Result<(), Trap> {
    match (ty, value) {
        (Ty::Nil, Decoded::Nil) => Ok(()),
        (Ty::Bool, Decoded::Bool(v)) => {
            bool_byte(*v, out);
            Ok(())
        }
        (Ty::I8, Decoded::I8(v)) => {
            out.extend_from_slice(&v.to_le_bytes());
            Ok(())
        }
        (Ty::I16, Decoded::I16(v)) => {
            out.extend_from_slice(&v.to_le_bytes());
            Ok(())
        }
        (Ty::I32, Decoded::I32(v)) => {
            out.extend_from_slice(&v.to_le_bytes());
            Ok(())
        }
        (Ty::I64, Decoded::I64(v)) => {
            out.extend_from_slice(&v.to_le_bytes());
            Ok(())
        }
        (Ty::U8, Decoded::U8(v)) => {
            out.push(*v);
            Ok(())
        }
        (Ty::U16, Decoded::U16(v)) => {
            out.extend_from_slice(&v.to_le_bytes());
            Ok(())
        }
        (Ty::U32, Decoded::U32(v)) => {
            out.extend_from_slice(&v.to_le_bytes());
            Ok(())
        }
        (Ty::U64, Decoded::U64(v)) => {
            out.extend_from_slice(&v.to_le_bytes());
            Ok(())
        }
        (Ty::F32, Decoded::F32(v)) => {
            out.extend_from_slice(&v.to_le_bytes());
            Ok(())
        }
        (Ty::F64, Decoded::F64(v)) => {
            out.extend_from_slice(&v.to_le_bytes());
            Ok(())
        }
        (Ty::Str, Decoded::Str(v)) => {
            str_bytes(v, out);
            Ok(())
        }
        (Ty::Bytes, Decoded::Bytes(v)) => {
            bytes_value(v, out);
            Ok(())
        }
        (Ty::Opaque, Decoded::Opaque(v)) => {
            out.extend_from_slice(&v.to_le_bytes());
            Ok(())
        }
        (Ty::Opt(_inner), Decoded::Opt(None)) => {
            out.push(0);
            Ok(())
        }
        (Ty::Opt(inner), Decoded::Opt(Some(v))) => {
            out.push(1);
            encode_ty(inner, v, out)
        }
        (Ty::Tuple(parts), Decoded::Tuple(items)) if parts.len() == items.len() => {
            out.extend_from_slice(&(items.len() as u32).to_le_bytes());
            for (p, item) in parts.iter().zip(items.iter()) {
                encode_ty(p, item, out)?;
            }
            Ok(())
        }
        (Ty::Array(inner), Decoded::Array(items)) => {
            out.extend_from_slice(&(items.len() as u32).to_le_bytes());
            for item in items {
                encode_ty(inner, item, out)?;
            }
            Ok(())
        }
        (Ty::Map(key, value), Decoded::Map(entries)) => {
            if !is_map_key_ty(key) {
                return Err(invalid("map key shape is not an admitted key type"));
            }
            out.extend_from_slice(&(entries.len() as u32).to_le_bytes());
            for (k, v) in entries {
                encode_ty(key, k, out)?;
                encode_ty(value, v, out)?;
            }
            Ok(())
        }
        _ => Err(invalid("payload type mismatch")),
    }
}

/// Encode a decoded value into the normalized payload form: opaque handles
/// are appended to `refs` as provider-local u32 handles and omitted from the
/// payload bytes (the host's normalized packet framing).
pub fn encode_normalized_ty(
    ty: &Ty,
    value: &Decoded,
    refs: &mut Vec<u32>,
    out: &mut Vec<u8>,
) -> Result<(), Trap> {
    match (ty, value) {
        (Ty::Nil, Decoded::Nil) => Ok(()),
        (Ty::Bool, Decoded::Bool(v)) => {
            bool_byte(*v, out);
            Ok(())
        }
        (Ty::I8, Decoded::I8(v)) => {
            out.extend_from_slice(&v.to_le_bytes());
            Ok(())
        }
        (Ty::I16, Decoded::I16(v)) => {
            out.extend_from_slice(&v.to_le_bytes());
            Ok(())
        }
        (Ty::I32, Decoded::I32(v)) => {
            out.extend_from_slice(&v.to_le_bytes());
            Ok(())
        }
        (Ty::I64, Decoded::I64(v)) => {
            out.extend_from_slice(&v.to_le_bytes());
            Ok(())
        }
        (Ty::U8, Decoded::U8(v)) => {
            out.push(*v);
            Ok(())
        }
        (Ty::U16, Decoded::U16(v)) => {
            out.extend_from_slice(&v.to_le_bytes());
            Ok(())
        }
        (Ty::U32, Decoded::U32(v)) => {
            out.extend_from_slice(&v.to_le_bytes());
            Ok(())
        }
        (Ty::U64, Decoded::U64(v)) => {
            out.extend_from_slice(&v.to_le_bytes());
            Ok(())
        }
        (Ty::F32, Decoded::F32(v)) => {
            out.extend_from_slice(&v.to_le_bytes());
            Ok(())
        }
        (Ty::F64, Decoded::F64(v)) => {
            out.extend_from_slice(&v.to_le_bytes());
            Ok(())
        }
        (Ty::Str, Decoded::Str(v)) => {
            str_bytes(v, out);
            Ok(())
        }
        (Ty::Bytes, Decoded::Bytes(v)) => {
            bytes_value(v, out);
            Ok(())
        }
        (Ty::Opaque, Decoded::Opaque(v)) => {
            refs.push(*v);
            Ok(())
        }
        (Ty::Opt(_inner), Decoded::Opt(None)) => {
            out.push(0);
            Ok(())
        }
        (Ty::Opt(inner), Decoded::Opt(Some(v))) => {
            out.push(1);
            encode_normalized_ty(inner, v, refs, out)
        }
        (Ty::Tuple(parts), Decoded::Tuple(items)) if parts.len() == items.len() => {
            out.extend_from_slice(&(items.len() as u32).to_le_bytes());
            for (p, item) in parts.iter().zip(items.iter()) {
                encode_normalized_ty(p, item, refs, out)?;
            }
            Ok(())
        }
        (Ty::Array(inner), Decoded::Array(items)) => {
            out.extend_from_slice(&(items.len() as u32).to_le_bytes());
            for item in items {
                encode_normalized_ty(inner, item, refs, out)?;
            }
            Ok(())
        }
        (Ty::Map(key, value), Decoded::Map(entries)) => {
            if !is_map_key_ty(key) {
                return Err(invalid("map key shape is not an admitted key type"));
            }
            out.extend_from_slice(&(entries.len() as u32).to_le_bytes());
            for (k, v) in entries {
                encode_normalized_ty(key, k, refs, out)?;
                encode_normalized_ty(value, v, refs, out)?;
            }
            Ok(())
        }
        _ => Err(invalid("payload type mismatch")),
    }
}

pub fn decode_ty(ty: &Ty, c: &mut Cursor<'_>) -> Result<Decoded, Trap> {
    Ok(match ty {
        Ty::Nil => Decoded::Nil,
        Ty::Bool => Decoded::Bool(bool_from(c.u8()?)?),
        Ty::I8 => Decoded::I8(i8::from_le_bytes([c.take(1)?[0]])),
        Ty::I16 => {
            let s = c.take(2)?;
            Decoded::I16(i16::from_le_bytes([s[0], s[1]]))
        }
        Ty::I32 => {
            let s = c.take(4)?;
            Decoded::I32(i32::from_le_bytes([s[0], s[1], s[2], s[3]]))
        }
        Ty::I64 => {
            let s = c.take(8)?;
            Decoded::I64(i64::from_le_bytes([
                s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7],
            ]))
        }
        Ty::U8 => Decoded::U8(c.u8()?),
        Ty::U16 => {
            let s = c.take(2)?;
            Decoded::U16(u16::from_le_bytes([s[0], s[1]]))
        }
        Ty::U32 => Decoded::U32(c.u32()?),
        Ty::U64 => Decoded::U64(c.u64()?),
        Ty::F32 => {
            let s = c.take(4)?;
            Decoded::F32(f32::from_le_bytes([s[0], s[1], s[2], s[3]]))
        }
        Ty::F64 => {
            let s = c.take(8)?;
            Decoded::F64(f64::from_le_bytes([
                s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7],
            ]))
        }
        Ty::Str => {
            let n = read_len(c)?;
            let b = c.take(n)?;
            Decoded::Str(
                String::from_utf8(b.to_vec()).map_err(|_| invalid("invalid utf-8 string"))?,
            )
        }
        Ty::Bytes => {
            let n = read_len(c)?;
            Decoded::Bytes(c.take(n)?.to_vec())
        }
        Ty::Opaque => Decoded::Opaque(c.u32()?),
        Ty::Opt(inner) => match c.u8()? {
            0 => Decoded::Opt(None),
            1 => Decoded::Opt(Some(Box::new(decode_ty(inner, c)?))),
            _ => return Err(invalid("invalid option tag")),
        },
        Ty::Tuple(parts) => {
            let n = c.u32()? as usize;
            if n != parts.len() {
                return Err(invalid("tuple arity mismatch"));
            }
            let mut items = Vec::with_capacity(n);
            for p in parts {
                items.push(decode_ty(p, c)?);
            }
            Decoded::Tuple(items)
        }
        Ty::Array(inner) => {
            let n = read_len(c)?;
            if n > c.remaining().saturating_add(1) && n > (1 << 20) {
                return Err(invalid("array length exceeds payload"));
            }
            let mut items = Vec::with_capacity(n.min(1024));
            for _ in 0..n {
                items.push(decode_ty(inner, c)?);
            }
            Decoded::Array(items)
        }
        Ty::Map(key, value) => {
            if !is_map_key_ty(key) {
                return Err(invalid("map key shape is not an admitted key type"));
            }
            let n = read_len(c)?;
            if n > c.remaining() {
                return Err(invalid("map length exceeds payload"));
            }
            let mut entries = Vec::with_capacity(n.min(1024));
            for _ in 0..n {
                entries.push((decode_ty(key, c)?, decode_ty(value, c)?));
            }
            Decoded::Map(entries)
        }
    })
}

/// A Rust-value-free decoded payload tree used by the SDK's dynamic helpers.
#[derive(Clone, Debug, PartialEq)]
pub enum Decoded {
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
    Opaque(u32),
    Opt(Option<Box<Decoded>>),
    Tuple(Vec<Decoded>),
    Array(Vec<Decoded>),
    Map(Vec<(Decoded, Decoded)>),
}
