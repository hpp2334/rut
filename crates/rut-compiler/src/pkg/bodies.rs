//! The package's body bands: roots lower from the typed IR recorded by
//! `typecheck::own` — never re-walked, never queued.

use crate::graph::CompileInputs;
use crate::host::HostRows;
use crate::keyed::{BodyKey, NodeId, NodeKey};
use crate::pkg::build::Build;
use crate::pkg::lower::place::PlaceCtx;
use crate::pkg::scope::PkgScope;
use crate::pkg::state::{BodyNode, BodySpec, TcResult, Types};
use rut_ir::Interner;

pub(crate) fn run<'a>(
    scope: &PkgScope<'a>,
    names: &mut Interner,
    inputs: &CompileInputs<'a>,
    types: &mut Types,
    build: &mut Build<'a>,
    hosts: &mut HostRows,
    roots: Vec<BodySpec>,
) -> TcResult<()> {
    let mut ctx = PlaceCtx::for_package(inputs, scope, types, names, hosts, build);
    run_ctx(&mut ctx, roots)
}

fn run_ctx(ctx: &mut PlaceCtx<'_, '_>, roots: Vec<BodySpec>) -> TcResult<()> {
    let mut failed = false;
    for root in roots {
        let key = root_key(ctx, &root);
        let ir = match ctx.build.body_ir(&key).cloned() {
            Some(ir) => ir,
            None => {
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
                    crate::pkg::body::FnCompiler::compile(
                        scope, names, inputs, hosts, types, build, &root, 0,
                    )
                };
                match compiled {
                    Ok(Some(ir)) => {
                        ctx.build.put_body_ir(key.clone(), ir.clone());
                        ir
                    }
                    Ok(None) => continue,
                    Err(()) => {
                        failed = true;
                        continue;
                    }
                }
            }
        };
        let shape = match crate::pkg::lower::root_shape(ctx, &key, &ir) {
            Ok(s) => s,
            Err(()) => {
                failed = true;
                continue;
            }
        };
        if crate::pkg::lower::body(ctx, key, &ir, shape).is_err() {
            failed = true;
        }
    }
    if failed {
        Err(())
    } else {
        Ok(())
    }
}

fn root_key(_ctx: &PlaceCtx<'_, '_>, inst: &BodySpec) -> BodyKey {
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
    BodyKey::Node { node, type_args }
}
