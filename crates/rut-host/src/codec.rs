//! Shape-driven packet and payload codec on the host side: normalized
//! `PacketHeader` packets (opaque handles listed in `opaque_refs`) and raw
//! provider payloads (opaque local handles inline little-endian u32).

use std::fmt;

use rut_abi::packet::{
    encode_trap_packet, PacketHeader, RutPacketStatus, TrapKind, TrapPacket,
    MAX_ENCODED_TRAP_PACKET_BYTES, PACKET_HEADER_BYTES,
};
use rut_abi::refs::{RutArrayHandle, RutBytesHandle, RutMapHandle, RutStringHandle};
use rut_abi::shape::{
    Node, Shape, TY_BOOLEAN, TY_BYTES, TY_FLOAT32, TY_FLOAT64, TY_INT16, TY_INT32, TY_INT64,
    TY_INT8, TY_NIL, TY_OPAQUE, TY_STRING, TY_UINT16, TY_UINT32, TY_UINT64, TY_UINT8,
};

use crate::{HostOpaque, HostValue, Trap};

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Ty {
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

pub(crate) fn parse_shape(shape: &Shape) -> Result<Ty, Trap> {
    let nodes = shape.nodes();
    let mut at = 0usize;
    let ty = parse_ty(nodes, &mut at)?;
    if at != nodes.len() {
        return Err(Trap::new(TrapKind::Invalid, "trailing nodes in host shape"));
    }
    Ok(ty)
}

fn parse_ty(nodes: &[Node], at: &mut usize) -> Result<Ty, Trap> {
    let node = nodes
        .get(*at)
        .ok_or_else(|| Trap::new(TrapKind::Invalid, "truncated host shape"))?;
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
            _ => return Err(Trap::new(TrapKind::Invalid, "unsupported host shape leaf")),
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
                    TrapKind::Invalid,
                    "map key shape is not an admitted key type",
                ));
            }
            let value = parse_ty(nodes, at)?;
            Ok(Ty::Map(Box::new(key), Box::new(value)))
        }
        Node::Future => Err(Trap::new(
            TrapKind::Invalid,
            "Future is answer-only and not a payload shape",
        )),
    }
}

#[derive(Clone)]
pub(crate) enum PVal {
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
    Str(RutStringHandle),
    Bytes(RutBytesHandle),
    Opaque(u32),
    Opt(Option<Box<PVal>>),
    Tuple(Vec<PVal>),
    Array(RutArrayHandle<PVal>),
    Map(RutMapHandle<PVal, PVal>),
}

impl fmt::Debug for PVal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PVal::Nil => f.write_str("Nil"),
            PVal::Bool(b) => f.debug_tuple("Bool").field(b).finish(),
            PVal::I8(x) => f.debug_tuple("I8").field(x).finish(),
            PVal::I16(x) => f.debug_tuple("I16").field(x).finish(),
            PVal::I32(x) => f.debug_tuple("I32").field(x).finish(),
            PVal::I64(x) => f.debug_tuple("I64").field(x).finish(),
            PVal::U8(x) => f.debug_tuple("U8").field(x).finish(),
            PVal::U16(x) => f.debug_tuple("U16").field(x).finish(),
            PVal::U32(x) => f.debug_tuple("U32").field(x).finish(),
            PVal::U64(x) => f.debug_tuple("U64").field(x).finish(),
            PVal::F32(x) => f.debug_tuple("F32").field(x).finish(),
            PVal::F64(x) => f.debug_tuple("F64").field(x).finish(),
            PVal::Str(s) => f.debug_tuple("Str").field(&s.as_str()).finish(),
            PVal::Bytes(b) => f.debug_tuple("Bytes").field(&b.as_slice()).finish(),
            PVal::Opaque(h) => f.debug_tuple("Opaque").field(h).finish(),
            PVal::Opt(v) => f.debug_tuple("Opt").field(v).finish(),
            PVal::Tuple(items) => f.debug_tuple("Tuple").field(items).finish(),
            PVal::Array(items) => {
                let items: Vec<PVal> = items.iter().collect();
                f.debug_tuple("Array").field(&items).finish()
            }
            PVal::Map(entries) => {
                let entries: Vec<(PVal, PVal)> = entries.iter().collect();
                f.debug_tuple("Map").field(&entries).finish()
            }
        }
    }
}

impl PartialEq for PVal {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (PVal::Nil, PVal::Nil) => true,
            (PVal::Bool(a), PVal::Bool(b)) => a == b,
            (PVal::I8(a), PVal::I8(b)) => a == b,
            (PVal::I16(a), PVal::I16(b)) => a == b,
            (PVal::I32(a), PVal::I32(b)) => a == b,
            (PVal::I64(a), PVal::I64(b)) => a == b,
            (PVal::U8(a), PVal::U8(b)) => a == b,
            (PVal::U16(a), PVal::U16(b)) => a == b,
            (PVal::U32(a), PVal::U32(b)) => a == b,
            (PVal::U64(a), PVal::U64(b)) => a == b,
            (PVal::F32(a), PVal::F32(b)) => a == b,
            (PVal::F64(a), PVal::F64(b)) => a == b,
            (PVal::Str(a), PVal::Str(b)) => a == b,
            (PVal::Bytes(a), PVal::Bytes(b)) => a == b,
            (PVal::Opaque(a), PVal::Opaque(b)) => a == b,
            (PVal::Opt(a), PVal::Opt(b)) => a == b,
            (PVal::Tuple(a), PVal::Tuple(b)) => a == b,
            (PVal::Array(a), PVal::Array(b)) => {
                a.len() == b.len() && a.iter().zip(b.iter()).all(|(x, y)| x == y)
            }
            (PVal::Map(a), PVal::Map(b)) => {
                a.len() == b.len()
                    && a.iter()
                        .zip(b.iter())
                        .all(|((ak, av), (bk, bv))| ak == bk && av == bv)
            }
            _ => false,
        }
    }
}

fn bad(msg: &str) -> Trap {
    Trap::new(TrapKind::Invalid, msg)
}

// ---- HostValue <-> PVal ----

fn int_to_i128(v: &HostValue) -> Option<i128> {
    Some(match v {
        HostValue::Int8(x) => *x as i128,
        HostValue::Int16(x) => *x as i128,
        HostValue::Int32(x) => *x as i128,
        HostValue::Int64(x) => *x as i128,
        HostValue::Uint8(x) => *x as i128,
        HostValue::Uint16(x) => *x as i128,
        HostValue::Uint32(x) => *x as i128,
        HostValue::Uint64(x) => *x as i128,
        _ => return None,
    })
}

fn convert_int<T>(v: &HostValue, lo: i128, hi: i128, f: impl Fn(i128) -> T) -> Result<T, Trap> {
    let x = int_to_i128(v).ok_or_else(|| bad("expected integer argument"))?;
    if x < lo || x > hi {
        return Err(bad("integer argument out of range"));
    }
    Ok(f(x))
}

pub(crate) fn host_value_to_pval(ty: &Ty, v: &HostValue) -> Result<PVal, Trap> {
    Ok(match (ty, v) {
        (Ty::Nil, HostValue::Nil) => PVal::Nil,
        (Ty::Bool, HostValue::Boolean(b)) => PVal::Bool(*b),
        (Ty::I8, _) => PVal::I8(convert_int(v, i8::MIN as i128, i8::MAX as i128, |x| {
            x as i8
        })?),
        (Ty::I16, _) => PVal::I16(convert_int(v, i16::MIN as i128, i16::MAX as i128, |x| {
            x as i16
        })?),
        (Ty::I32, _) => PVal::I32(convert_int(v, i32::MIN as i128, i32::MAX as i128, |x| {
            x as i32
        })?),
        (Ty::I64, _) => PVal::I64(convert_int(v, i64::MIN as i128, i64::MAX as i128, |x| {
            x as i64
        })?),
        (Ty::U8, _) => PVal::U8(convert_int(v, 0, u8::MAX as i128, |x| x as u8)?),
        (Ty::U16, _) => PVal::U16(convert_int(v, 0, u16::MAX as i128, |x| x as u16)?),
        (Ty::U32, _) => PVal::U32(convert_int(v, 0, u32::MAX as i128, |x| x as u32)?),
        (Ty::U64, _) => PVal::U64(convert_int(v, 0, u64::MAX as i128, |x| x as u64)?),
        (Ty::F32, HostValue::Float32(x)) => PVal::F32(*x),
        (Ty::F32, HostValue::Float64(x)) => PVal::F32(*x as f32),
        (Ty::F64, HostValue::Float64(x)) => PVal::F64(*x),
        (Ty::F64, HostValue::Float32(x)) => PVal::F64(*x as f64),
        (Ty::Str, HostValue::String(s)) => PVal::Str(s.clone()),
        (Ty::Bytes, HostValue::Bytes(b)) => PVal::Bytes(b.clone()),
        (Ty::Opaque, HostValue::Opaque(o)) => PVal::Opaque(o.raw_handle()),
        (Ty::Opt(_inner), HostValue::Option(None)) => PVal::Opt(None),
        (Ty::Opt(inner), HostValue::Option(Some(v))) => {
            PVal::Opt(Some(Box::new(host_value_to_pval(inner, v)?)))
        }
        (Ty::Tuple(parts), HostValue::Tuple(items)) => {
            if parts.len() != items.len() {
                return Err(bad("tuple argument arity mismatch"));
            }
            let mut out = Vec::with_capacity(items.len());
            for (p, item) in parts.iter().zip(items.iter()) {
                out.push(host_value_to_pval(p, item)?);
            }
            PVal::Tuple(out)
        }
        (Ty::Array(elem), HostValue::Array(items)) => {
            let mut out = Vec::with_capacity(items.len());
            for item in items.iter() {
                out.push(host_value_to_pval(elem, &item)?);
            }
            PVal::Array(RutArrayHandle::from_vec(out))
        }
        (Ty::Map(kty, vty), HostValue::Map(entries)) => {
            let mut out = Vec::with_capacity(entries.len());
            for (key, value) in entries.iter() {
                out.push((
                    host_value_to_pval(kty, &key)?,
                    host_value_to_pval(vty, &value)?,
                ));
            }
            PVal::Map(RutMapHandle::from_entries(out))
        }
        _ => return Err(bad("host value does not match row shape")),
    })
}

pub(crate) fn host_values_to_pvals(
    shapes: &[Shape],
    values: &[HostValue],
) -> Result<Vec<PVal>, Trap> {
    if shapes.len() != values.len() {
        return Err(bad("argument count does not match row signature"));
    }
    let mut out = Vec::with_capacity(shapes.len());
    for (s, v) in shapes.iter().zip(values.iter()) {
        let ty = parse_shape(s)?;
        out.push(host_value_to_pval(&ty, v)?);
    }
    Ok(out)
}

pub(crate) fn pval_single_to_host_value(
    shape: &Shape,
    val: &PVal,
    adopt: &mut dyn FnMut(u32) -> Result<HostOpaque, Trap>,
) -> Result<HostValue, Trap> {
    let ty = parse_shape(shape)?;
    pval_one(&ty, val, adopt)
}

fn pval_one(
    ty: &Ty,
    v: &PVal,
    adopt: &mut dyn FnMut(u32) -> Result<HostOpaque, Trap>,
) -> Result<HostValue, Trap> {
    Ok(match (ty, v) {
        (Ty::Nil, PVal::Nil) => HostValue::Nil,
        (Ty::Bool, PVal::Bool(b)) => HostValue::Boolean(*b),
        (Ty::I8, PVal::I8(x)) => HostValue::Int8(*x),
        (Ty::I16, PVal::I16(x)) => HostValue::Int16(*x),
        (Ty::I32, PVal::I32(x)) => HostValue::Int32(*x),
        (Ty::I64, PVal::I64(x)) => HostValue::Int64(*x),
        (Ty::U8, PVal::U8(x)) => HostValue::Uint8(*x),
        (Ty::U16, PVal::U16(x)) => HostValue::Uint16(*x),
        (Ty::U32, PVal::U32(x)) => HostValue::Uint32(*x),
        (Ty::U64, PVal::U64(x)) => HostValue::Uint64(*x),
        (Ty::F32, PVal::F32(x)) => HostValue::Float32(*x),
        (Ty::F64, PVal::F64(x)) => HostValue::Float64(*x),
        (Ty::Str, PVal::Str(s)) => HostValue::String(s.clone()),
        (Ty::Bytes, PVal::Bytes(b)) => HostValue::Bytes(b.clone()),
        (Ty::Opaque, PVal::Opaque(h)) => HostValue::Opaque(adopt(*h)?),
        (Ty::Opt(_inner), PVal::Opt(None)) => HostValue::Option(None),
        (Ty::Opt(inner), PVal::Opt(Some(x))) => {
            HostValue::Option(Some(Box::new(pval_one(inner, x, adopt)?)))
        }
        (Ty::Tuple(parts), PVal::Tuple(items)) => {
            if parts.len() != items.len() {
                return Err(bad("tuple result arity mismatch"));
            }
            let mut out = Vec::with_capacity(items.len());
            for (p, item) in parts.iter().zip(items.iter()) {
                out.push(pval_one(p, item, &mut *adopt)?);
            }
            HostValue::Tuple(out)
        }
        (Ty::Array(elem), PVal::Array(items)) => {
            let mut out = Vec::with_capacity(items.len());
            for item in items.iter() {
                out.push(pval_one(elem, &item, &mut *adopt)?);
            }
            HostValue::Array(RutArrayHandle::from_vec(out))
        }
        (Ty::Map(kty, vty), PVal::Map(entries)) => {
            let mut out = Vec::with_capacity(entries.len());
            for (key, value) in entries.iter() {
                out.push((
                    pval_one(kty, &key, &mut *adopt)?,
                    pval_one(vty, &value, &mut *adopt)?,
                ));
            }
            HostValue::Map(RutMapHandle::from_entries(out))
        }
        _ => return Err(bad("decoded value does not match row shape")),
    })
}

// ---- payload encoding/decoding ----

struct Enc<'a> {
    out: Vec<u8>,
    refs: &'a mut Vec<u32>,
    normalized: bool,
    opaque: &'a mut dyn FnMut(u32) -> Result<u32, Trap>,
}

fn enc_ty(ty: &Ty, v: &PVal, e: &mut Enc<'_>) -> Result<(), Trap> {
    match (ty, v) {
        (Ty::Nil, PVal::Nil) => {}
        (Ty::Bool, PVal::Bool(b)) => e.out.push(if *b { 1 } else { 0 }),
        (Ty::I8, PVal::I8(x)) => e.out.extend_from_slice(&x.to_le_bytes()),
        (Ty::I16, PVal::I16(x)) => e.out.extend_from_slice(&x.to_le_bytes()),
        (Ty::I32, PVal::I32(x)) => e.out.extend_from_slice(&x.to_le_bytes()),
        (Ty::I64, PVal::I64(x)) => e.out.extend_from_slice(&x.to_le_bytes()),
        (Ty::U8, PVal::U8(x)) => e.out.push(*x),
        (Ty::U16, PVal::U16(x)) => e.out.extend_from_slice(&x.to_le_bytes()),
        (Ty::U32, PVal::U32(x)) => e.out.extend_from_slice(&x.to_le_bytes()),
        (Ty::U64, PVal::U64(x)) => e.out.extend_from_slice(&x.to_le_bytes()),
        (Ty::F32, PVal::F32(x)) => e.out.extend_from_slice(&x.to_le_bytes()),
        (Ty::F64, PVal::F64(x)) => e.out.extend_from_slice(&x.to_le_bytes()),
        (Ty::Str, PVal::Str(s)) => {
            let bytes = s.as_str().as_bytes();
            e.out.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
            e.out.extend_from_slice(bytes);
        }
        (Ty::Bytes, PVal::Bytes(b)) => {
            let bytes = b.as_slice();
            e.out.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
            e.out.extend_from_slice(bytes);
        }
        (Ty::Opaque, PVal::Opaque(h)) => {
            if e.normalized {
                let global = (e.opaque)(*h)?;
                e.refs.push(global);
            } else {
                e.out.extend_from_slice(&h.to_le_bytes());
            }
        }
        (Ty::Opt(_inner), PVal::Opt(None)) => e.out.push(0),
        (Ty::Opt(inner), PVal::Opt(Some(x))) => {
            e.out.push(1);
            enc_ty(inner, x, e)?;
        }
        (Ty::Tuple(parts), PVal::Tuple(items)) => {
            if parts.len() != items.len() {
                return Err(bad("tuple encode arity mismatch"));
            }
            e.out.extend_from_slice(&(items.len() as u32).to_le_bytes());
            for (p, item) in parts.iter().zip(items.iter()) {
                enc_ty(p, item, e)?;
            }
        }
        (Ty::Array(elem), PVal::Array(items)) => {
            e.out.extend_from_slice(&(items.len() as u32).to_le_bytes());
            for item in items.iter() {
                enc_ty(elem, &item, e)?;
            }
        }
        (Ty::Map(kty, vty), PVal::Map(entries)) => {
            e.out
                .extend_from_slice(&(entries.len() as u32).to_le_bytes());
            for (key, value) in entries.iter() {
                enc_ty(kty, &key, e)?;
                enc_ty(vty, &value, e)?;
            }
        }
        _ => return Err(bad("payload value does not match shape")),
    }
    Ok(())
}

pub(crate) fn encode_normalized_payload(
    shapes: &[Shape],
    vals: &[PVal],
    opaque: &mut dyn FnMut(u32) -> Result<u32, Trap>,
) -> Result<(Vec<u8>, Vec<u32>), Trap> {
    if shapes.len() != vals.len() {
        return Err(bad("value count does not match shape count"));
    }
    let mut refs = Vec::new();
    let mut e = Enc {
        out: Vec::new(),
        refs: &mut refs,
        normalized: true,
        opaque,
    };
    for (s, v) in shapes.iter().zip(vals.iter()) {
        let ty = parse_shape(s)?;
        enc_ty(&ty, v, &mut e)?;
    }
    Ok((std::mem::take(&mut e.out), refs))
}

pub(crate) fn encode_provider_payload(shapes: &[Shape], vals: &[PVal]) -> Result<Vec<u8>, Trap> {
    if shapes.len() != vals.len() {
        return Err(bad("value count does not match shape count"));
    }
    let mut refs = Vec::new();
    let mut noop = |h: u32| Ok(h);
    let mut e = Enc {
        out: Vec::new(),
        refs: &mut refs,
        normalized: false,
        opaque: &mut noop,
    };
    for (s, v) in shapes.iter().zip(vals.iter()) {
        let ty = parse_shape(s)?;
        enc_ty(&ty, v, &mut e)?;
    }
    Ok(std::mem::take(&mut e.out))
}

struct Dec {
    bytes: RutBytesHandle,
    pos: usize,
    refs: Vec<u32>,
    ref_idx: usize,
    normalized: bool,
}

impl Dec {
    fn remaining(&self) -> usize {
        self.bytes.len().saturating_sub(self.pos)
    }

    fn take_range(&mut self, n: usize) -> Result<(usize, usize), Trap> {
        let end = self
            .pos
            .checked_add(n)
            .ok_or_else(|| bad("payload length overflow"))?;
        if end > self.bytes.len() {
            return Err(bad("truncated payload"));
        }
        let start = self.pos;
        self.pos = end;
        Ok((start, end))
    }

    fn u8(&mut self) -> Result<u8, Trap> {
        let (start, end) = self.take_range(1)?;
        Ok(self.bytes.as_slice()[start..end][0])
    }
    fn u16(&mut self) -> Result<u16, Trap> {
        let (start, end) = self.take_range(2)?;
        let s = &self.bytes.as_slice()[start..end];
        Ok(u16::from_le_bytes([s[0], s[1]]))
    }
    fn u32(&mut self) -> Result<u32, Trap> {
        let (start, end) = self.take_range(4)?;
        let s = &self.bytes.as_slice()[start..end];
        Ok(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
    }
    fn u64(&mut self) -> Result<u64, Trap> {
        let (start, end) = self.take_range(8)?;
        let s = &self.bytes.as_slice()[start..end];
        Ok(u64::from_le_bytes([
            s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7],
        ]))
    }
    fn take_bytes(&mut self, n: usize) -> Result<RutBytesHandle, Trap> {
        let (start, end) = self.take_range(n)?;
        Ok(self.bytes.slice(start, end))
    }
    fn next_ref(&mut self) -> Result<u32, Trap> {
        let r = self
            .refs
            .get(self.ref_idx)
            .copied()
            .ok_or_else(|| bad("normalized packet missing opaque ref"))?;
        self.ref_idx += 1;
        Ok(r)
    }
}

fn dec_ty(ty: &Ty, d: &mut Dec) -> Result<PVal, Trap> {
    Ok(match ty {
        Ty::Nil => PVal::Nil,
        Ty::Bool => match d.u8()? {
            0 => PVal::Bool(false),
            1 => PVal::Bool(true),
            _ => return Err(bad("invalid bool byte")),
        },
        Ty::I8 => {
            let b = d.u8()?;
            PVal::I8(b as i8)
        }
        Ty::I16 => PVal::I16(d.u16()? as i16),
        Ty::I32 => PVal::I32(d.u32()? as i32),
        Ty::I64 => PVal::I64(d.u64()? as i64),
        Ty::U8 => PVal::U8(d.u8()?),
        Ty::U16 => PVal::U16(d.u16()?),
        Ty::U32 => PVal::U32(d.u32()?),
        Ty::U64 => PVal::U64(d.u64()?),
        Ty::F32 => PVal::F32(f32::from_bits(d.u32()?)),
        Ty::F64 => PVal::F64(f64::from_bits(d.u64()?)),
        Ty::Str => {
            let n = d.u32()? as usize;
            let b = d.take_bytes(n)?;
            PVal::Str(RutStringHandle::from_bytes(b).map_err(|_| bad("invalid utf-8 string"))?)
        }
        Ty::Bytes => {
            let n = d.u32()? as usize;
            if n > 256 * 1024 * 1024 {
                return Err(bad("bytes length exceeds cap"));
            }
            PVal::Bytes(d.take_bytes(n)?)
        }
        Ty::Opaque => {
            let h = if d.normalized {
                d.next_ref()?
            } else {
                d.u32()?
            };
            PVal::Opaque(h)
        }
        Ty::Opt(inner) => match d.u8()? {
            0 => PVal::Opt(None),
            1 => PVal::Opt(Some(Box::new(dec_ty(inner, d)?))),
            _ => return Err(bad("invalid option tag")),
        },
        Ty::Tuple(parts) => {
            let n = d.u32()? as usize;
            if n != parts.len() {
                return Err(bad("tuple arity mismatch"));
            }
            let mut items = Vec::with_capacity(n);
            for p in parts {
                items.push(dec_ty(p, d)?);
            }
            PVal::Tuple(items)
        }
        Ty::Array(elem) => {
            let n = d.u32()? as usize;
            if n > d.remaining().saturating_add(1) && n > 1 << 20 {
                return Err(bad("array length exceeds payload"));
            }
            let mut items = Vec::with_capacity(n.min(1024));
            for _ in 0..n {
                items.push(dec_ty(elem, d)?);
            }
            PVal::Array(RutArrayHandle::from_vec(items))
        }
        Ty::Map(kty, vty) => {
            let n = d.u32()? as usize;
            if n > d.remaining() {
                return Err(bad("map length exceeds payload"));
            }
            let mut entries = Vec::with_capacity(n.min(1024));
            for _ in 0..n {
                let key = dec_ty(kty, d)?;
                let value = dec_ty(vty, d)?;
                entries.push((key, value));
            }
            PVal::Map(RutMapHandle::from_entries(entries))
        }
    })
}

pub(crate) fn decode_normalized_payload(
    shapes: &[Shape],
    payload: RutBytesHandle,
    refs: &[u32],
) -> Result<(Vec<PVal>, usize), Trap> {
    let mut d = Dec {
        bytes: payload,
        pos: 0,
        refs: refs.to_vec(),
        ref_idx: 0,
        normalized: true,
    };
    let mut out = Vec::with_capacity(shapes.len());
    for s in shapes {
        let ty = parse_shape(s)?;
        out.push(dec_ty(&ty, &mut d)?);
    }
    if d.pos != d.bytes.len() {
        return Err(bad("trailing payload bytes"));
    }
    Ok((out, d.ref_idx))
}

pub(crate) fn decode_provider_payload(
    shapes: &[Shape],
    payload: RutBytesHandle,
) -> Result<Vec<PVal>, Trap> {
    let mut d = Dec {
        bytes: payload,
        pos: 0,
        refs: Vec::new(),
        ref_idx: 0,
        normalized: false,
    };
    let mut out = Vec::with_capacity(shapes.len());
    for s in shapes {
        let ty = parse_shape(s)?;
        out.push(dec_ty(&ty, &mut d)?);
    }
    if d.pos != d.bytes.len() {
        return Err(bad("trailing provider payload bytes"));
    }
    Ok(out)
}

// ---- normalized packet framing ----

/// Parse an owned normalized packet into its header, `opaque_refs` and a
/// shared payload view over the same backing buffer (no payload copy).
pub(crate) fn parse_owned_packet(
    bytes: Vec<u8>,
) -> Result<(PacketHeader, Vec<u32>, RutBytesHandle), Trap> {
    let backing = RutBytesHandle::from(bytes);
    let hdr = PacketHeader::decode(backing.as_slice())
        .ok_or_else(|| bad("invalid normalized packet header"))?;
    let total = hdr
        .total_len()
        .ok_or_else(|| bad("packet length overflow"))?;
    if total != backing.len() {
        return Err(bad("packet length mismatch"));
    }
    let refs_end = PACKET_HEADER_BYTES
        .checked_add(
            (hdr.opaque_ref_count as usize)
                .checked_mul(4)
                .ok_or_else(|| bad("packet opaque_refs overflow"))?,
        )
        .ok_or_else(|| bad("packet opaque_refs overflow"))?;
    if refs_end > total {
        return Err(bad("packet opaque_refs exceed packet length"));
    }
    let mut refs = Vec::with_capacity(hdr.opaque_ref_count as usize);
    let raw = backing.as_slice();
    let mut at = PACKET_HEADER_BYTES;
    while at < refs_end {
        let s = &raw[at..at + 4];
        refs.push(u32::from_le_bytes([s[0], s[1], s[2], s[3]]));
        at += 4;
    }
    let payload = backing.slice(refs_end, total);
    Ok((hdr, refs, payload))
}

pub(crate) fn build_packet(status: RutPacketStatus, refs: &[u32], payload: &[u8]) -> Vec<u8> {
    let hdr = PacketHeader::new(status, payload.len() as u32, refs.len() as u32);
    let mut out = vec![0u8; PACKET_HEADER_BYTES + refs.len() * 4 + payload.len()];
    hdr.encode(&mut out);
    let mut at = PACKET_HEADER_BYTES;
    for r in refs {
        out[at..at + 4].copy_from_slice(&r.to_le_bytes());
        at += 4;
    }
    out[at..].copy_from_slice(payload);
    out
}

pub(crate) fn trap_from_packet_bytes(bytes: &[u8]) -> Result<Trap, Trap> {
    let tp = TrapPacket::decode(bytes).ok_or_else(|| bad("invalid trap packet"))?;
    Ok(Trap::from_packet(&tp))
}

pub(crate) fn trap_packet_bytes(kind: TrapKind, message: &str) -> Vec<u8> {
    let mut buf = vec![0u8; MAX_ENCODED_TRAP_PACKET_BYTES];
    let (n, _) = encode_trap_packet(
        kind.as_u32(),
        None,
        message.as_bytes(),
        &[],
        false,
        &mut buf,
    )
    .unwrap_or((0, false));
    buf.truncate(n);
    buf
}
