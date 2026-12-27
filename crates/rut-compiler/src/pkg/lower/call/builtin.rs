//! Builtin receivers, static calls, ambient calls, intrinsics and erasure boxes.

use rut_ir::ops::*;
use rut_ir::sym;

use super::super::expr::SliceInfo;
use super::super::*;
use crate::pkg::Compile;

/// The lowering-side method families (selected from the target symbol and
/// the receiver type; not recorded IR).
#[derive(Clone, Debug)]
pub(crate) enum MethodImpl {
    Map,
    Str,
    Bytes,
    Float,
    Sequence,
}

/// The lowering-side static builtin families.
#[derive(Clone, Debug)]
pub(crate) enum StaticLane {
    MapNew { with_capacity: bool },
    BytesFrom,
    BytesZeroed,
    BytesConcat,
    StrJoin,
    StrFromCode,
}

/// The lowering-side ambient constructor families.
#[derive(Clone, Debug)]
pub(crate) enum AmbientKind {
    Opaque,
    Unopaque { boxed: TypeKey },
    Str,
}

impl<'a, 'b> Lowerer<'a, 'b> {
    pub(crate) fn lower_opaque_downcast(
        &mut self,
        want: TypeId,
        orecv: u16,
        sp: ModuleFileSpan,
    ) -> TcResult<TypeId> {
        let nty = self.ty(&TypeKey::Opt(Box::new(self.key(want))))?;
        let eq = self.new_reg(TY_BOOL);
        self.emit(
            Op::Holds {
                dst: eq,
                obj: orecv,
                ty: want,
            },
            sp,
        );
        let dst = self.new_reg(nty);
        let l_some = self.code.new_lab();
        let l_none = self.code.new_lab();
        let l_end = self.code.new_lab();
        self.br(eq, l_some, l_none);
        self.code.bind_lab(l_some);
        self.emit(Op::MovRef { dst, src: orecv }, sp);
        self.jmp(l_end);
        self.code.bind_lab(l_none);
        self.emit(Op::ConstRaw { dst, bits: 0 }, sp);
        self.code.bind_lab(l_end);
        Ok(nty)
    }

    pub(crate) fn lower_ambient(
        &mut self,
        kind: &AmbientKind,
        args: &[u16],
        arg_tys: &[TypeId],
        sp: ModuleFileSpan,
    ) -> TcResult<TypeId> {
        match kind {
            AmbientKind::Opaque => {
                let src = *args.first().ok_or(())?;
                let dst = self.new_reg(TY_OPAQUE);
                self.emit(
                    Op::Box {
                        dst,
                        val: src,
                        ty: arg_tys[0],
                    },
                    sp,
                );
                Ok(TY_OPAQUE)
            }
            AmbientKind::Unopaque { boxed } => {
                let want = self.ty(boxed)?;
                let o = *args.first().ok_or(())?;
                let dst = self.new_reg(want);
                self.emit(
                    Op::Unbox {
                        dst,
                        box_: o,
                        ty: want,
                    },
                    sp,
                );
                Ok(want)
            }
            AmbientKind::Str => {
                let src = *args.first().ok_or(())?;
                let dst = self.new_reg(TY_STR);
                let (argv_off, argc) = self.pool_args(&[src]);
                self.emit(
                    Op::CallNat {
                        nat: Nat::Str,
                        recv: NOREG,
                        argv_off,
                        argc,
                        dst,
                    },
                    sp,
                );
                Ok(TY_STR)
            }
        }
    }

    pub(crate) fn lower_bytes_alloc(
        &mut self,
        has_len: bool,
        args: &[u16],
        sp: ModuleFileSpan,
    ) -> TcResult<TypeId> {
        let len_reg = if has_len {
            *args.first().ok_or(())?
        } else {
            let z = self.new_reg(TY_I32);
            self.emit(Op::ConstRaw { dst: z, bits: 0 }, sp);
            z
        };
        let dst = self.new_reg(TY_BYTES);
        self.emit(
            Op::ArrNew {
                dst,
                ty: TY_BYTES,
                len: len_reg,
            },
            sp,
        );
        Ok(TY_BYTES)
    }

    pub(crate) fn lower_static(
        &mut self,
        lane: &StaticLane,
        node_ty: &TypeKey,
        args: &[u16],
        sp: ModuleFileSpan,
    ) -> TcResult<TypeId> {
        match lane {
            StaticLane::MapNew { with_capacity } => {
                let cap = if *with_capacity {
                    *args.first().ok_or(())?
                } else {
                    let r = self.new_reg(TY_I32);
                    self.emit(Op::ConstRaw { dst: r, bits: 0 }, sp);
                    r
                };
                let map_ty = self.ty(node_ty)?;
                let dst = self.new_reg(map_ty);
                self.emit(
                    Op::MapNew {
                        dst,
                        ty: map_ty,
                        cap,
                    },
                    sp,
                );
                Ok(map_ty)
            }
            StaticLane::BytesFrom => {
                let src = *args.first().ok_or(())?;
                let dst = self.new_reg(TY_BYTES);
                self.emit(
                    Op::Own {
                        dst,
                        src,
                        ty: TY_BYTES,
                    },
                    sp,
                );
                Ok(TY_BYTES)
            }
            StaticLane::BytesZeroed => {
                let len_reg = *args.first().ok_or(())?;
                let dst = self.new_reg(TY_BYTES);
                self.emit(
                    Op::ArrNew {
                        dst,
                        ty: TY_BYTES,
                        len: len_reg,
                    },
                    sp,
                );
                Ok(TY_BYTES)
            }
            StaticLane::BytesConcat => {
                let a = *args.first().ok_or(())?;
                let b = *args.get(1).ok_or(())?;
                let dst = self.new_reg(TY_BYTES);
                let (argv_off, argc) = self.pool_args(&[b]);
                self.emit(
                    Op::CallNat {
                        nat: Nat::BytesConcat,
                        recv: a,
                        argv_off,
                        argc,
                        dst,
                    },
                    sp,
                );
                Ok(TY_BYTES)
            }
            StaticLane::StrJoin => {
                let src = *args.first().ok_or(())?;
                let dst = self.new_reg(TY_STR);
                let (argv_off, argc) = self.pool_args(&[src]);
                self.emit(
                    Op::CallNat {
                        nat: Nat::StrJoin,
                        recv: NOREG,
                        argv_off,
                        argc,
                        dst,
                    },
                    sp,
                );
                Ok(TY_STR)
            }
            StaticLane::StrFromCode => {
                let cp = *args.first().ok_or(())?;
                let dst = self.new_reg(TY_STR);
                let (argv_off, argc) = self.pool_args(&[cp]);
                self.emit(
                    Op::CallNat {
                        nat: Nat::StrFromCode,
                        recv: NOREG,
                        argv_off,
                        argc,
                        dst,
                    },
                    sp,
                );
                Ok(TY_STR)
            }
        }
    }

    #[allow(clippy::too_many_arguments)] // the call node's resolved builtin facts
    pub(crate) fn lower_builtin_method(
        &mut self,
        imp: &MethodImpl,
        recv_reg: u16,
        recv_ty_key: &TypeKey,
        args: &[u16],
        name: rut_ir::IdentId,
        key_key: &Option<TypeKey>,
        val_key: &Option<TypeKey>,
        sp: ModuleFileSpan,
    ) -> TcResult<TypeId> {
        let rt = self.ty(recv_ty_key)?;
        match imp {
            MethodImpl::Map => self.lower_map_builtin(recv_reg, args, name, key_key, val_key, sp),
            MethodImpl::Str => self.lower_str_builtin(recv_reg, args, name, sp),
            MethodImpl::Bytes => self.lower_bytes_builtin(recv_reg, args, name, sp),
            MethodImpl::Float => self.lower_float_builtin(rt, recv_reg, args, name, sp),
            MethodImpl::Sequence => self.lower_sequence_builtin(rt, recv_reg, args, name, sp),
        }
    }

    fn lower_map_builtin(
        &mut self,
        recv_reg: u16,
        args: &[u16],
        name: rut_ir::IdentId,
        key_key: &Option<TypeKey>,
        val_key: &Option<TypeKey>,
        sp: ModuleFileSpan,
    ) -> TcResult<TypeId> {
        let _ = key_key.as_ref().map(|k| self.ty(k)).transpose()?;
        let val = val_key
            .as_ref()
            .map(|k| self.ty(k))
            .transpose()?
            .unwrap_or(TY_NIL);
        if name == sym::PUT {
            let kreg = *args.first().ok_or(())?;
            let mut argv = vec![kreg];
            if val != TY_NIL {
                let vreg = *args.get(1).ok_or(())?;
                let opt = self.ty(&TypeKey::Opt(Box::new(self.key(val))))?;
                let box_reg = self.new_reg(opt);
                self.emit(
                    Op::MakeOpt {
                        dst: box_reg,
                        src: vreg,
                        ty: opt,
                    },
                    sp,
                );
                argv.push(box_reg);
            }
            let dst = self.new_reg(TY_BOOL);
            let (argv_off, argc) = self.pool_args(&argv);
            self.emit(
                Op::CallNat {
                    nat: Nat::TablePut,
                    recv: recv_reg,
                    argv_off,
                    argc,
                    dst,
                },
                sp,
            );
            Ok(TY_BOOL)
        } else if name == sym::GET {
            let kreg = *args.first().ok_or(())?;
            let answer = self.ty(&TypeKey::Opt(Box::new(self.key(val))))?;
            let dst = self.new_reg(answer);
            let (argv_off, argc) = self.pool_args(&[kreg]);
            self.emit(
                Op::CallNat {
                    nat: Nat::TableGet,
                    recv: recv_reg,
                    argv_off,
                    argc,
                    dst,
                },
                sp,
            );
            Ok(answer)
        } else if name == sym::HAS || name == sym::REMOVE {
            let kreg = *args.first().ok_or(())?;
            let nat = if name == sym::HAS {
                Nat::TableHas
            } else {
                Nat::TableRemove
            };
            let dst = self.new_reg(TY_BOOL);
            let (argv_off, argc) = self.pool_args(&[kreg]);
            self.emit(
                Op::CallNat {
                    nat,
                    recv: recv_reg,
                    argv_off,
                    argc,
                    dst,
                },
                sp,
            );
            Ok(TY_BOOL)
        } else if name == sym::LEN {
            let dst = self.new_reg(TY_I32);
            let (argv_off, argc) = self.pool_args(&[]);
            self.emit(
                Op::CallNat {
                    nat: Nat::TableLen,
                    recv: recv_reg,
                    argv_off,
                    argc,
                    dst,
                },
                sp,
            );
            Ok(TY_I32)
        } else {
            Err(())
        }
    }

    fn lower_str_builtin(
        &mut self,
        recv_reg: u16,
        args: &[u16],
        name: rut_ir::IdentId,
        sp: ModuleFileSpan,
    ) -> TcResult<TypeId> {
        if name == sym::SLICE {
            let fr = *args.first().ok_or(())?;
            let tr = *args.get(1).ok_or(())?;
            let dst = self.new_reg(TY_STR);
            let (argv_off, argc) = self.pool_args(&[fr, tr]);
            self.emit(
                Op::CallNat {
                    nat: Nat::StrSlice,
                    recv: recv_reg,
                    argv_off,
                    argc,
                    dst,
                },
                sp,
            );
            Ok(TY_STR)
        } else if name == sym::LEN {
            let info = SliceInfo {
                source: SliceKindIr::Str,
                elem: TY_STR,
            };
            let _ = self.emit_slice_len(recv_reg, &info, sp)?;
            Ok(TY_I32)
        } else if name == sym::CODE_AT {
            let ir = *args.first().ok_or(())?;
            let dst = self.new_reg(TY_U32);
            self.emit(
                Op::StrCodeAt {
                    dst,
                    s: recv_reg,
                    idx: ir,
                },
                sp,
            );
            self.code.set_last_reg(dst);
            Ok(TY_U32)
        } else if name == sym::STARTS_WITH {
            let hr = *args.first().ok_or(())?;
            let dst = self.new_reg(TY_BOOL);
            let (argv_off, argc) = self.pool_args(&[hr]);
            self.emit(
                Op::CallNat {
                    nat: Nat::StrStartsWith,
                    recv: recv_reg,
                    argv_off,
                    argc,
                    dst,
                },
                sp,
            );
            Ok(TY_BOOL)
        } else {
            Err(())
        }
    }

    fn lower_bytes_builtin(
        &mut self,
        recv_reg: u16,
        args: &[u16],
        name: rut_ir::IdentId,
        sp: ModuleFileSpan,
    ) -> TcResult<TypeId> {
        if name == sym::LEN {
            let info = SliceInfo {
                source: SliceKindIr::Bytes,
                elem: TY_U8,
            };
            let _ = self.emit_slice_len(recv_reg, &info, sp)?;
            Ok(TY_I32)
        } else if name == sym::SLICE {
            let fr = *args.first().ok_or(())?;
            let tr = *args.get(1).ok_or(())?;
            let live = self.new_reg(TY_I32);
            {
                let (argv_off, argc) = self.pool_args(&[]);
                self.emit(
                    Op::CallNat {
                        nat: Nat::ArrLen,
                        recv: recv_reg,
                        argv_off,
                        argc,
                        dst: live,
                    },
                    sp,
                );
            }
            let dst = self.new_reg(TY_BYTES);
            {
                let (argv_off, argc) = self.pool_args(&[fr, tr, live]);
                self.emit(
                    Op::CallNat {
                        nat: Nat::ArrSlice,
                        recv: recv_reg,
                        argv_off,
                        argc,
                        dst,
                    },
                    sp,
                );
            }
            self.code.set_last_reg(dst);
            Ok(TY_BYTES)
        } else {
            Err(())
        }
    }

    fn lower_float_builtin(
        &mut self,
        rt: TypeId,
        recv_reg: u16,
        args: &[u16],
        name: rut_ir::IdentId,
        sp: ModuleFileSpan,
    ) -> TcResult<TypeId> {
        let prim_id = if rt == TY_F32 { sym::F32 } else { sym::F64 };
        let Some(nat) = rut_ir::primitives::float_member(prim_id, name) else {
            return Err(());
        };
        let dst = self.new_reg(rt);
        let (argv_off, argc) = self.pool_args(args);
        self.emit(
            Op::CallNat {
                nat,
                recv: recv_reg,
                argv_off,
                argc,
                dst,
            },
            sp,
        );
        Ok(rt)
    }

    fn lower_sequence_builtin(
        &mut self,
        rt: TypeId,
        recv_reg: u16,
        args: &[u16],
        name: rut_ir::IdentId,
        sp: ModuleFileSpan,
    ) -> TcResult<TypeId> {
        let source = match *self.compile.types.table().kind(rt) {
            TyKind::Array { .. } => SliceKindIr::Array,
            TyKind::Str => SliceKindIr::Str,
            TyKind::Bytes => SliceKindIr::Bytes,
            _ => return Err(()),
        };
        let elem = match source {
            SliceKindIr::Array => match *self.compile.types.table().kind(rt) {
                TyKind::Array { elem } => elem,
                _ => return Err(()),
            },
            SliceKindIr::Str => TY_STR,
            SliceKindIr::Bytes => TY_U8,
        };
        let info = SliceInfo { source, elem };
        if name == sym::LEN {
            let _ = self.emit_slice_len(recv_reg, &info, sp)?;
            Ok(TY_I32)
        } else if name == sym::SLICE {
            let fr = *args.first().ok_or(())?;
            let tr = *args.get(1).ok_or(())?;
            let live = self.new_reg(TY_I32);
            {
                let (argv_off, argc) = self.pool_args(&[]);
                self.emit(
                    Op::CallNat {
                        nat: Nat::ArrLen,
                        recv: recv_reg,
                        argv_off,
                        argc,
                        dst: live,
                    },
                    sp,
                );
            }
            let dst = self.new_reg(rt);
            {
                let (argv_off, argc) = self.pool_args(&[fr, tr, live]);
                self.emit(
                    Op::CallNat {
                        nat: Nat::ArrSlice,
                        recv: recv_reg,
                        argv_off,
                        argc,
                        dst,
                    },
                    sp,
                );
            }
            Ok(rt)
        } else if name == sym::PUSH {
            let arg = *args.first().ok_or(())?;
            let dst = self.new_reg(TY_NIL);
            {
                let (argv_off, argc) = self.pool_args(&[arg]);
                self.emit(
                    Op::CallNat {
                        nat: Nat::ArrPush,
                        recv: recv_reg,
                        argv_off,
                        argc,
                        dst,
                    },
                    sp,
                );
            }
            Ok(TY_NIL)
        } else if name == sym::POP {
            let dst = self.new_reg(elem);
            {
                let (argv_off, argc) = self.pool_args(&[]);
                self.emit(
                    Op::CallNat {
                        nat: Nat::ArrPop,
                        recv: recv_reg,
                        argv_off,
                        argc,
                        dst,
                    },
                    sp,
                );
            }
            self.code.set_last_reg(dst);
            Ok(elem)
        } else {
            Err(())
        }
    }

    #[allow(clippy::too_many_arguments)] // the resolved call facts — plumbing
    pub(crate) fn lower_builtin_call(
        &mut self,
        _node: IrNode,
        symbol: &rut_ir::IdentId,
        recv_reg: Option<u16>,
        recv_ty: Option<TypeId>,
        args: &[u16],
        arg_tys: &[TypeId],
        facts: &CallFacts,
        node_ty: &TypeKey,
        sp: ModuleFileSpan,
    ) -> TcResult<TypeId> {
        if let Some(rreg) = recv_reg {
            let rt = recv_ty.ok_or(())?;
            if let TyKind::Prim(p) = self.compile.types.table().kind(rt) {
                if p.is_int() {
                    if let Some(i) = self.compile.scope.builtin_impl(*symbol, rt) {
                        let rhs = *args.first().ok_or(())?;
                        return self.lower_numeric_method(i, rt, rreg, rhs, sp);
                    }
                }
            }
            let (imp, key, val) = match self.compile.types.table().kind(rt).clone() {
                TyKind::Map { key, val } => (
                    MethodImpl::Map,
                    Some(self.key_of(key)),
                    Some(self.key_of(val)),
                ),
                TyKind::Str => (MethodImpl::Str, None, None),
                TyKind::Bytes => (MethodImpl::Bytes, None, None),
                TyKind::Prim(_) => (MethodImpl::Float, None, None),
                TyKind::Array { .. } => (MethodImpl::Sequence, None, None),
                _ => return Err(()),
            };
            return self.lower_builtin_method(
                &imp,
                rreg,
                &self.key_of(rt),
                args,
                *symbol,
                &key,
                &val,
                sp,
            );
        }
        if symbol == &rut_ir::sym::IS_SAME_TYPE {
            let bits = facts.folded_bool.ok_or(())?;
            let dst = self.new_reg(TY_BOOL);
            self.emit(
                rut_ir::ops::Op::ConstRaw {
                    dst,
                    bits: bits as u64,
                },
                sp,
            );
            self.code.mark_cond_fold(dst, bits);
            return Ok(TY_BOOL);
        }
        if symbol == &rut_ir::sym::OPAQUE {
            return self.lower_ambient(&AmbientKind::Opaque, args, arg_tys, sp);
        }
        if symbol == &rut_ir::sym::UNOPAQUE {
            let nt = self.ty(node_ty)?;
            let want = self.key_of(nt);
            return self.lower_ambient(&AmbientKind::Unopaque { boxed: want }, args, arg_tys, sp);
        }
        if symbol == &rut_ir::sym::STR {
            return self.lower_ambient(&AmbientKind::Str, args, arg_tys, sp);
        }
        if symbol == &rut_ir::sym::BYTES {
            return self.lower_bytes_alloc(!args.is_empty(), args, sp);
        }
        if symbol == &rut_ir::sym::NEW || symbol == &rut_ir::sym::WITH_CAPACITY {
            return self.lower_static(
                &StaticLane::MapNew {
                    with_capacity: symbol == &rut_ir::sym::WITH_CAPACITY,
                },
                node_ty,
                args,
                sp,
            );
        }
        if symbol == &rut_ir::sym::FROM {
            return self.lower_static(&StaticLane::BytesFrom, node_ty, args, sp);
        }
        if symbol == &rut_ir::sym::ZEROED {
            return self.lower_static(&StaticLane::BytesZeroed, node_ty, args, sp);
        }
        if symbol == &rut_ir::sym::CONCAT {
            return self.lower_static(&StaticLane::BytesConcat, node_ty, args, sp);
        }
        if symbol == &rut_ir::sym::JOIN {
            return self.lower_static(&StaticLane::StrJoin, node_ty, args, sp);
        }
        if symbol == &rut_ir::sym::FROM_CODE {
            return self.lower_static(&StaticLane::StrFromCode, node_ty, args, sp);
        }
        if symbol == &rut_ir::sym::DOWNCAST {
            let result_ty = self.ty(node_ty)?;
            let TyKind::Opt { elem } = *self.compile.types.table().kind(result_ty) else {
                return Err(());
            };
            let orecv = *args.first().ok_or(())?;
            return self.lower_opaque_downcast(elem, orecv, sp);
        }
        Err(())
    }
}

/// The D9 builtin member ladder: the result key of a method on a
/// builtin receiver (`prim`, `str`, `bytes`, `[T]`, `map<K, V>`),
/// from the placed `TyKind` — the same table lowering's builtin
/// member lowering follows.
impl Compile<'_> {
    pub(crate) fn builtin_member_ty(&self, recv: TypeId, name: IdentId) -> Option<TypeKey> {
        use rut_ir::types::{PrimTy, TY_BOOL, TY_I32, TY_STR, TY_U32};
        let kind = self.types.table().kind(recv).clone();
        match kind {
            TyKind::Prim(p) => {
                // integer numeric methods: the primitive-impl table
                if let Some(i) = self.scope.builtin_impl(name, recv) {
                    return Some(match i {
                        rut_ir::ops::Intrinsic::CheckedAdd
                        | rut_ir::ops::Intrinsic::CheckedSub
                        | rut_ir::ops::Intrinsic::CheckedMul => {
                            TypeKey::Tuple(vec![self.types.key_of(recv), TypeKey::Fixed(TY_BOOL)])
                        }
                        _ => self.types.key_of(recv),
                    });
                }
                // float math surface: every member answers the receiver's width
                if matches!(p, PrimTy::F32 | PrimTy::F64) {
                    let prim_id = if matches!(p, PrimTy::F32) {
                        sym::F32
                    } else {
                        sym::F64
                    };
                    if rut_ir::primitives::float_member(prim_id, name).is_some() {
                        return Some(self.types.key_of(recv));
                    }
                }
                None
            }
            TyKind::Array { elem } => match name {
                n if n == sym::LEN => Some(TypeKey::Fixed(TY_I32)),
                n if n == sym::SLICE => Some(self.types.key_of(recv)),
                n if n == sym::PUSH => Some(TypeKey::Fixed(rut_ir::types::TY_NIL)),
                n if n == sym::POP => Some(self.types.key_of(elem)),
                _ => None,
            },
            TyKind::Str => match name {
                n if n == sym::LEN => Some(TypeKey::Fixed(TY_I32)),
                n if n == sym::SLICE => Some(TypeKey::Fixed(TY_STR)),
                n if n == sym::CODE_AT => Some(TypeKey::Fixed(TY_U32)),
                n if n == sym::STARTS_WITH => Some(TypeKey::Fixed(TY_BOOL)),
                _ => None,
            },
            TyKind::Bytes => match name {
                n if n == sym::LEN => Some(TypeKey::Fixed(TY_I32)),
                n if n == sym::SLICE => Some(TypeKey::Fixed(rut_ir::types::TY_BYTES)),
                _ => None,
            },
            TyKind::Map { val, .. } => match name {
                n if n == sym::LEN => Some(TypeKey::Fixed(TY_I32)),
                n if n == sym::GET => Some(TypeKey::Opt(Box::new(self.types.key_of(val)))),
                n if n == sym::PUT || n == sym::HAS || n == sym::REMOVE => {
                    Some(TypeKey::Fixed(TY_BOOL))
                }
                _ => None,
            },
            _ => None,
        }
    }
}
