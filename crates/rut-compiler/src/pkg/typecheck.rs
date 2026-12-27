//! The own-body typecheck stage: every own body root is typechecked
//! once into `Build::body_ir`; lowering happens later in `Compile::lower_bodies`.

use crate::pkg::body::FnCompiler;
use crate::pkg::roots::{body_key_of, Band};
use crate::pkg::state::TcResult;
use crate::pkg::Compile;

impl Compile<'_> {
    pub(crate) fn typecheck_own(&mut self) -> TcResult<()> {
        let mut roots_specs = self.roots(Band::Published);
        roots_specs.extend(self.roots(Band::Private));
        let mut failed = false;
        for inst in roots_specs {
            let key = body_key_of(&inst);
            if self.build.body_ir(&key).is_some() {
                continue;
            }
            match FnCompiler::compile(self, &inst) {
                Ok(Some(ir)) => self.build.put_body_ir(key, ir),
                Ok(None) => {}
                Err(()) => failed = true,
            }
        }
        if failed {
            Err(())
        } else {
            Ok(())
        }
    }
}
