//! Host-row calls (D8): declared host rows — one row whose ret is
//! `Future<T>` for a `host async function`.

use super::super::*;
use crate::keyed::{BodyKey, NativeId, NativeTable, NodeKey, TypeKey};

impl<'a, 'b> Lowerer<'a, 'b> {
    /// Synthesize the EngineNative body for a StackTrace/Weak member
    /// reference from the intrinsic table's wire signature.
    pub(crate) fn synth_engine_native(
        &mut self,
        id: NativeId,
        sp: ModuleFileSpan,
    ) -> TcResult<u32> {
        let e = NativeTable::get().entry(id).ok_or(())?;
        let key = BodyKey::EngineNative(id);
        let reg: Box<str> = format!("builtin::{}", e.host).into();
        let params_ids = self.resolve_wire_keys(&e.params, sp)?;
        let ret_id = self.resolve_wire_key(&e.ret, sp)?;
        let slot = self.build.body_slot(key.clone()).0;
        let code = rut_ir::program::FuncCode {
            name: reg.clone(),
            host: Some(reg),
            params: params_ids,
            ret: ret_id,
            regs: vec![],
            n_captures: 0,
            argv: vec![],
            labels: vec![],
            code: vec![],
            spans: vec![],
            pos: vec![],
        };
        self.build.define_body(key, code);
        Ok(slot)
    }

    fn resolve_wire_key(&mut self, key: &TypeKey, sp: ModuleFileSpan) -> TcResult<TypeId> {
        if let TypeKey::Fixed(id) = key {
            return Ok(*id);
        }
        if let Some(id) = self.types.lookup_key(key) {
            return Ok(id);
        }
        let mut ctx = self.place_ctx();
        match crate::pkg::state::Types::place(&mut ctx, key, sp) {
            Ok(id) => Ok(id),
            Err(e) => {
                let _ = e.record(&mut ctx, sp);
                Err(())
            }
        }
    }

    fn resolve_wire_keys(&mut self, keys: &[TypeKey], sp: ModuleFileSpan) -> TcResult<Vec<TypeId>> {
        keys.iter().map(|k| self.resolve_wire_key(k, sp)).collect()
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn lower_host_call(
        &mut self,
        ir: &TypedIr,
        node: IrNode,
        call: &CallIr,
        decl: &NodeKey,
        args: &[u16],
        node_ty: &TypeKey,
        sp: ModuleFileSpan,
    ) -> TcResult<TypeId> {
        let _ = (ir, node);
        let (key, facts) = {
            let ctx = self.place_ctx();
            (ctx.body_key(decl), ctx.decl_facts(decl))
        };
        if let Some(f) = &facts {
            debug_assert_eq!(f.linkage, rut_ir::program::Linkage::Host);
            if let crate::keyed::CallTarget::Host { type_args, .. } = &call.target {
                debug_assert_eq!(f.type_params, type_args.len());
            }
            let _ = (&f.params, &f.ret, &f.gated, &f.marker);
        }
        let fid = self.body_fid(&key, sp)?;
        let ret = self.ty(node_ty)?;
        let dst = if ret == TY_NIL {
            None
        } else {
            Some(self.new_reg(ret))
        };
        let (argv_off, argc) = self.pool_args(args);
        self.emit(
            rut_ir::ops::Op::Call {
                func: fid,
                argv_off,
                argc,
                dst: dst.unwrap_or(NOREG),
            },
            sp,
        );
        Ok(ret)
    }
}
