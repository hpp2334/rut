//! Host-row calls (D8): declared host rows — one row whose ret is
//! `Future<T>` for a `host async function`.

use super::super::*;
use crate::keyed::{BodyCode, BodyKey, HostBodyCode, NativeId, NativeTable, NodeKey, TypeKey};
use crate::session::HostKey;

impl<'a, 'b> Lowerer<'a, 'b> {
    /// Synthesize the host body for a StackTrace/Weak member reference
    /// from the intrinsic table's wire signature. The row is an
    /// ordinary host row under the member declaration's `BodyKey::Node`
    /// and `HostKey::builtin` (`ModuleId(0)`).
    pub(crate) fn synth_engine_native(
        &mut self,
        id: NativeId,
        member: &NodeKey,
        sp: ModuleFileSpan,
    ) -> TcResult<u32> {
        let e = NativeTable::get().entry(id).ok_or(())?;
        let key = BodyKey::Node {
            node: member.clone(),
            type_args: Vec::new(),
        };
        let params_ids = self.resolve_wire_keys(&e.params, sp)?;
        let ret_id = self.resolve_wire_key(&e.ret, sp)?;
        let host_key = HostKey::builtin(&member.pkg, e.host);
        let slot = self.compile.build.body_slot(key.clone()).0;
        self.compile.build.define_body(
            key,
            BodyCode::Host(HostBodyCode {
                host_key,
                params: params_ids,
                ret: ret_id,
            }),
        );
        Ok(slot)
    }

    fn resolve_wire_key(&mut self, key: &TypeKey, sp: ModuleFileSpan) -> TcResult<TypeId> {
        if let TypeKey::Fixed(id) = key {
            return Ok(*id);
        }
        if let Some(id) = self.compile.types.lookup_key(key) {
            return Ok(id);
        }
        match self.compile.place(key, sp) {
            Ok(id) => Ok(id),
            Err(e) => {
                let _ = e.record(&mut *self.compile, sp);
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
        call: &CallIr,
        decl: &NodeKey,
        args: &[u16],
        node_ty: &TypeKey,
        sp: ModuleFileSpan,
    ) -> TcResult<TypeId> {
        let (key, facts) = (self.compile.body_key(decl), self.compile.decl_facts(decl));
        if let Some(f) = &facts {
            debug_assert_eq!(f.linkage, rut_ir::program::Linkage::Host);
            if let crate::keyed::CallTarget::Host { type_args, .. } = &call.target {
                debug_assert_eq!(f.type_params, type_args.len());
            }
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
