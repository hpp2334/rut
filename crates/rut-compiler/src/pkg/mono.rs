//! The dispatch-table stages: vtable fills (`build_vtables`). A
//! specialization is lowered where it is asked; there is no
//! instantiation queue.

use crate::keyed::{LocalBody, LocalIface, LocalSlot, LocalTy};
use crate::pkg::state::TcResult;
use crate::pkg::Compile;

impl Compile<'_> {
    pub(crate) fn build_vtables(&mut self) -> TcResult<()> {
        let pairs = self.types.type_impls().to_vec();
        let mut failed = false;
        for (concrete, iface_id) in pairs {
            let desc = self.types.iface(iface_id).clone();
            for (midx, tm) in desc.methods.iter().enumerate() {
                let Some(slot) = self.types.iface_slot(iface_id, midx as u32) else {
                    continue;
                };
                let already = self.build.dispatch().vtables.iter().any(|(t, i, fills)| {
                    *t == LocalTy(concrete.as_bits())
                        && *i == LocalIface(iface_id)
                        && fills.iter().any(|(s, _)| *s == LocalSlot(slot))
                });
                if already {
                    continue;
                }
                self.build
                    .record_impl(LocalTy(concrete.as_bits()), LocalIface(iface_id));
                let member = self.member(concrete, &tm.name, &[]);
                let Some(mk) = member else {
                    continue;
                };
                let Some(key) = mk.body else {
                    continue;
                };
                let sp = crate::session::files::ModuleFileSpan::NONE;
                match self.body_fid(&key, sp) {
                    Ok(fid) => self.build.fill_vtable(
                        LocalTy(concrete.as_bits()),
                        LocalIface(iface_id),
                        LocalSlot(slot),
                        LocalBody(fid),
                    ),
                    Err(()) => failed = true,
                }
            }
        }
        if failed {
            Err(())
        } else {
            Ok(())
        }
    }
}
