//! Free-function calls (D8): direct, generic and host-backed targets.

use super::super::*;

impl<'a, 'b> Lowerer<'a, 'b> {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn lower_free_call(
        &mut self,
        ir: &TypedIr,
        node: IrNode,
        call: &CallIr,
        decl: &crate::keyed::NodeKey,
        type_args: &[TypeKey],
        args: &[u16],
        node_ty: &TypeKey,
        sp: ModuleFileSpan,
    ) -> TcResult<TypeId> {
        let _ = (ir, node);
        let (key, is_async) = {
            let ctx = self.place_ctx();
            let facts = ctx.decl_facts(decl);
            let key = if type_args.is_empty() {
                ctx.body_key(decl)
            } else {
                crate::keyed::BodyKey::Node {
                    node: decl.clone(),
                    type_args: type_args.to_vec(),
                }
            };
            (key, facts.map_or(call.facts.is_async, |f| f.is_async))
        };
        let fid = self.body_fid(&key, sp)?;
        self.emit_resolved_call(fid, None, args, is_async, false, false, node_ty, sp)
    }
}
