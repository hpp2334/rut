//! Deep cell teardown is iterative: a linked list of record cells drops
//! through the runtime worklist without exhausting the wasm stack, so a
//! depth that used to surface as a raw `Invalid` trap completes cleanly.

mod common;
use common as rut_vm;
use std::rc::Rc;

const LIST: &str = r#"
struct Node {
    public v: int32;
    public next: ?Node;
}

offer function main(depth: int32) -> int32 {
    let head: ?Node = nil;
    for (let i = 0; i < depth; i += 1) {
        head = Node { v: i, next: head };
    }
    let seen = 0;
    let p = head;
    while (p != nil) {
        seen += 1;
        p = p!.next;
    }
    head = nil;
    p = nil;
    return seen;
}
"#;

fn vm_for(src: &str) -> rut_vm::interp::Vm {
    let out = rut_driver::Session::builder()
        .bundle(rut_driver::BundleBuilder::module("app_main", src).build())
        .build()
        .compile();
    let out = match out {
        Ok(c) => common::GraphOutput::from_compiled(c.clone()),
        Err(e) => common::GraphOutput {
            diags: vec![common::test_diag(e.message)],
            program: None,
        },
    };
    assert!(out.diags.is_empty(), "{:?}", out.diags);
    let prog = out.program.expect("linked program");
    let limits = rut_vm::interp::Limits {
        fuel: Some(400_000_000),
        heap_limit_bytes: Some(256 * 1024 * 1024),
    };
    rut_vm::interp::Vm::builder()
        .program(Rc::new(prog))
        .limits(limits)
        .hosts(rut_vm::interp::HostRegistry::new())
        .build()
        .expect("vm")
}

#[test]
fn deep_linked_list_teardown_completes() {
    for depth in [980i32, 50_000i32] {
        let mut vm = vm_for(LIST);
        let seen = vm
            .call::<_, i32>("main", (depth,))
            .unwrap_or_else(|e| panic!("depth {depth} teardown failed: {e}"));
        assert_eq!(seen, depth, "depth {depth} list walked whole chain");
    }
}
