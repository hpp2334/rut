//! The layout law: two type rows name the same layout when their
//! `(name.id, inst, kind)` agree — recursively through every nested
//! type leaf. The host boundary's pair checks (the reflect lane) ask
//! it of the table; the rows are the one vocabulary.

use super::kind::TyKind;
use super::prim::TypeId;
use super::table::TypeTable;
use crate::sym;

impl TypeTable {
    /// The layout law's structural comparison: two type rows name the same
    /// layout when their `(name.id, inst, kind)` agree — recursively through
    /// every nested type leaf (`Fn` params, `Array`/`Opt` elements, record
    /// fields, interface base/args), bounded on recursive records.
    pub fn spelling_same(&self, a: TypeId, b: TypeId) -> bool {
        row_same(self, a, b, 32)
    }
}

fn row_same(types: &TypeTable, a: TypeId, b: TypeId, depth: u32) -> bool {
    if a == b {
        return true;
    }
    if depth == 0 {
        return false;
    }
    let (Some(ra), Some(rb)) = (types.try_type_at(a), types.try_type_at(b)) else {
        return false;
    };
    if ra.name.id != rb.name.id {
        return false;
    }
    match (&ra.inst, &rb.inst) {
        (None, None) => {}
        (Some(x), Some(y)) => {
            if x.args.len() != y.args.len()
                || (ra.name.id != sym::FUTURE && !row_same(types, x.base, y.base, depth - 1))
                || !x
                    .args
                    .iter()
                    .zip(y.args.iter())
                    .all(|(&p, &q)| row_same(types, p, q, depth - 1))
            {
                return false;
            }
        }
        _ => return false,
    }
    kind_same(types, &ra.kind, &rb.kind, depth)
}

fn kind_same(types: &TypeTable, x: &TyKind, y: &TyKind, depth: u32) -> bool {
    if depth == 0 {
        return true;
    }
    let d = depth - 1;
    match (x, y) {
        (TyKind::Nil, TyKind::Nil)
        | (TyKind::Str, TyKind::Str)
        | (TyKind::Bytes, TyKind::Bytes)
        | (TyKind::Opaque, TyKind::Opaque)
        | (TyKind::Err, TyKind::Err) => true,
        (TyKind::Prim(p), TyKind::Prim(q)) => p == q,
        (TyKind::Array { elem: p }, TyKind::Array { elem: q })
        | (TyKind::Opt { elem: p }, TyKind::Opt { elem: q }) => row_same(types, *p, *q, d),
        (TyKind::Map { key: kx, val: vx }, TyKind::Map { key: ky, val: vy }) => {
            row_same(types, *kx, *ky, d) && row_same(types, *vx, *vy, d)
        }
        (
            TyKind::Fn {
                params: px,
                ret: rx,
            },
            TyKind::Fn {
                params: py,
                ret: ry,
            },
        ) => {
            px.len() == py.len()
                && px
                    .iter()
                    .zip(py.iter())
                    .all(|(&p, &q)| row_same(types, p, q, d))
                && row_same(types, *rx, *ry, d)
        }
        (TyKind::Struct { fields: fx }, TyKind::Struct { fields: fy }) => {
            fx.len() == fy.len()
                && fx
                    .iter()
                    .zip(fy.iter())
                    .all(|(p, q)| p.name.id == q.name.id && row_same(types, p.ty, q.ty, d))
        }
        (
            TyKind::AsyncFrame {
                fields: fx,
                host: hx,
            },
            TyKind::AsyncFrame {
                fields: fy,
                host: hy,
            },
        ) => {
            hx == hy
                && fx.len() == fy.len()
                && fx
                    .iter()
                    .zip(fy.iter())
                    .all(|(p, q)| p.name.id == q.name.id && row_same(types, p.ty, q.ty, d))
        }
        (TyKind::Enum { members: mx }, TyKind::Enum { members: my }) => {
            mx.len() == my.len()
                && mx
                    .iter()
                    .zip(my.iter())
                    .all(|((n, v), (m, w))| n.id == m.id && v == w)
        }
        (
            TyKind::IfaceObj {
                base: bx, args: ax, ..
            },
            TyKind::IfaceObj {
                base: by, args: ay, ..
            },
        ) => {
            bx == by
                && ax.len() == ay.len()
                && ax
                    .iter()
                    .zip(ay.iter())
                    .all(|(&p, &q)| row_same(types, p, q, d))
        }
        (TyKind::Param { name: nx }, TyKind::Param { name: ny }) => nx.id == ny.id,
        _ => false,
    }
}
