//! Free-function calls (D8): direct, generic and host-backed targets.

use super::super::*;

impl<'a, 'b> Lowerer<'a, 'b> {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn lower_free_call(
        &mut self,
        call: &CallIr,
        decl: &crate::keyed::NodeKey,
        type_args: &[TypeKey],
        args: &[u16],
        node_ty: &TypeKey,
        sp: ModuleFileSpan,
    ) -> TcResult<TypeId> {
        let _ = call;
        let key = if type_args.is_empty() {
            self.compile.body_key(decl)
        } else {
            crate::keyed::BodyKey::Node {
                node: decl.clone(),
                type_args: type_args.to_vec(),
            }
        };
        let fid = self.body_fid(&key, sp)?;
        self.emit_resolved_call(fid, None, args, false, false, node_ty, sp)
    }
}
