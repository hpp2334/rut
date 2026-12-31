//! The dispatch-table stages: vtable fills (`build_vtables`) and the
//! per-type disposal rows (`disposal_impls`). A specialization is
//! lowered where it is asked; there is no instantiation queue.

use crate::keyed::{BodyKey, DeclSpec, LocalBody, LocalIface, LocalSlot, LocalTy};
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

    pub(crate) fn disposal_impls(&mut self) -> TcResult<()> {
        let decls: Vec<crate::keyed::DeclEntry> = self.build.decls().to_vec();
        let disposal = rut_ast::sym::DISPOSAL_MARKER;
        for d in &decls {
            let DeclSpec::Struct { methods, .. } = &d.kind else {
                continue;
            };
            let mut chosen = None;
            for mkey in methods {
                let Some(m) = decls.iter().find(|e| &e.key == mkey) else {
                    continue;
                };
                if let DeclSpec::Method {
                    marker: Some(n), ..
                } = &m.kind
                {
                    if n.id == disposal {
                        chosen = Some((d.key.clone(), m.key.clone()));
                        break;
                    }
                }
            }
            let Some((skey, mkey)) = chosen else {
                continue;
            };
            let ty_key = crate::keyed::TypeKey::Decl {
                decl: skey,
                type_args: Vec::new(),
            };
            let Some(ty) = self.types.lookup_key(&ty_key) else {
                continue;
            };
            let key = BodyKey::Node {
                node: mkey,
                type_args: Vec::new(),
            };
            match self.body_fid(&key, crate::session::files::ModuleFileSpan::NONE) {
                Ok(fid) => self
                    .build
                    .set_disposal(LocalTy(ty.as_bits()), LocalBody(fid)),
                Err(()) => return Err(()),
            }
        }
        Ok(())
    }
}
