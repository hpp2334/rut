//! The own-body typecheck stage: every own body root is typechecked
//! once into `Build::body_ir`; lowering happens later in `bodies::run`.

use crate::keyed::BodyKey;
use crate::pkg::body::FnCompiler;
use crate::pkg::lower::place::PlaceCtx;
use crate::pkg::roots;
use crate::pkg::state::{BodyNode, BodySpec, TcResult};

pub(crate) fn own(ctx: &mut PlaceCtx<'_, '_>) -> TcResult<()> {
    let mut roots_specs = roots::published(ctx.scope, ctx.build);
    roots_specs.extend(roots::private(ctx.scope, ctx.build));
    let mut failed = false;
    for inst in roots_specs {
        let key = root_key(ctx, &inst);
        if ctx.build.body_ir(&key).is_some() {
            continue;
        }
        let compiled = {
            let PlaceCtx {
                inputs,
                scope,
                types,
                names,
                hosts,
                build,
                ..
            } = ctx;
            FnCompiler::compile(scope, names, inputs, hosts, types, build, &inst, 0)
        };
        match compiled {
            Ok(Some(ir)) => ctx.build.put_body_ir(key, ir),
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

fn root_key(_ctx: &PlaceCtx<'_, '_>, inst: &BodySpec) -> BodyKey {
    use crate::keyed::{NodeId, NodeKey};
    let type_args = Vec::new();
    let node = match &inst.key {
        BodyNode::Free(at) => NodeKey {
            pkg: at.pkg.clone(),
            module: at.at.file,
            node: NodeId {
                kind: at.at.value.any().kind,
                idx: at.at.value.any().idx,
            },
        },
        BodyNode::Method(at) => NodeKey {
            pkg: at.pkg.clone(),
            module: at.at.file,
            node: NodeId {
                kind: at.at.value.any().kind,
                idx: at.at.value.any().idx,
            },
        },
    };
    let _ = type_args;
    BodyKey::Node { node, type_args }
}
