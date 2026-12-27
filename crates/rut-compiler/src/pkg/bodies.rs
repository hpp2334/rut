//! The package's body bands: roots lower from the typed IR recorded by
//! `Compile::typecheck_own` — never re-walked, never queued.

use crate::pkg::body::FnCompiler;
use crate::pkg::roots::{body_key_of, Band};
use crate::pkg::state::TcResult;
use crate::pkg::Compile;

impl Compile<'_> {
    pub(crate) fn lower_bodies(&mut self, band: Band) -> TcResult<()> {
        let roots = self.roots(band);
        let mut failed = false;
        for root in roots {
            let key = body_key_of(&root);
            let ir = match self.build.body_ir(&key).cloned() {
                Some(ir) => ir,
                None => match FnCompiler::compile(self, &root) {
                    Ok(Some(ir)) => {
                        self.build.put_body_ir(key.clone(), ir.clone());
                        ir
                    }
                    Ok(None) => continue,
                    Err(()) => {
                        failed = true;
                        continue;
                    }
                },
            };
            let shape = match self.root_shape(&key, &ir) {
                Ok(s) => s,
                Err(()) => {
                    failed = true;
                    continue;
                }
            };
            if self.lower_body(key, &ir, shape).is_err() {
                failed = true;
            }
        }
        if failed {
            Err(())
        } else {
            Ok(())
        }
    }
}
