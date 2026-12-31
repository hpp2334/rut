//! The record-element shape gate (task D — the packed program runs as
//! the source program runs):
//!
//! The shape the todolist app spells is a CONSUMER-LOCAL record:
//! `[Todo]` where `Todo` is the app's own struct — the element row is
//! requester-scoped, staged into the owner by the seed law. This gate
//! pins that shape through BOTH lanes: the directory world (source
//! bodies) and the source-zip world (the same sources packed and
//! parsed back), compile clean, verify clean, and run to the same
//! answer.

use std::path::Path;

mod common;
use common as rut_vm;
use common::{empty, pack_zip};

/// The consumer-local record shape: `Todo` is the app's own struct and
/// the element of the builtin `[T]` — the array rides a FIELD of the
/// app's own struct, and `[]` + `push` is called from inside a METHOD —
/// the instantiation requested mid-compile.
const TODO_APP: &str = r#"
struct Todo {
    title: string;
    done: boolean;
}

struct TodoList {
    items: [Todo];
    next_id: int32;

    function new() -> Self {
        let items: [Todo] = [];
        return Self { items: items, next_id: 1 };
    }

    function add(self, title: string) -> int32 {
        self.items.push(Todo { title: title, done: false });
        return self.items.length();
    }
}

offer function main() -> int32 {
    let list = TodoList::new();
    list.add("a");
    let d = list.add("b");
    return d * 10 + list.items.length();
}
"#;

fn write(dir: &Path, name: &str, text: &str) {
    let p = dir.join(name);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, text).unwrap();
}

/// The app as a project dir (no deps: `[T]` is builtin).
fn app_dir(tag: &str) -> rut_testkit::Scratch {
    let dir = rut_testkit::Scratch::new(&format!("packed-record-{tag}"));
    write(&dir, "rut.jsonc", r#"{"name": "app"}"#);
    write(&dir, "src/index.rut", TODO_APP);
    dir
}

/// The dir lane: the app compiles as source.
fn dir_lane() -> common::GraphOutput {
    let program = rut_driver::Bundle::builder()
        .pkg(
            rut_driver::Pkg::builder("app", TODO_APP)
                .manifest(rut_driver::Manifest::lib("app", &[]))
                .build(),
        )
        .root("app")
        .build();
    compile(program)
}

/// The source-zip lane: the whole closure packed, parsed back,
/// compiled, run.
fn packed_lane(tag: &str) -> common::GraphOutput {
    let app = app_dir(tag);
    let bytes = pack_zip(&app, &empty()).expect("pack the app closure");
    let program = rut_driver::Bundle::parse(&bytes).expect("parse the packed closure");
    compile(program)
}

fn compile(program: rut_driver::Bundle) -> common::GraphOutput {
    let c = rut_driver::Session::builder()
        .bundle(program)
        .build()
        .compile()
        .expect("the consumer compiles");
    assert!(
        common::GraphOutput::from_compiled(c.clone())
            .diags
            .is_empty(),
        "diags:\n{}",
        common::GraphOutput::from_compiled(c.clone())
            .diags
            .iter()
            .map(|d| d.message.clone())
            .collect::<Vec<_>>()
            .join("\n")
    );
    common::GraphOutput::from_compiled(c.clone())
}

fn run(graph: &common::GraphOutput, tag: &str) -> i32 {
    let prog = graph.program.clone().expect("linked");
    let flat = prog;
    let mut vm = rut_vm::interp::Vm::builder()
        .program(std::rc::Rc::new(flat))
        .limits(rut_vm::interp::Limits {
            fuel: Some(50_000_000),
            heap_limit_bytes: Some(64 * 1024 * 1024),
        })
        .build()
        .unwrap_or_else(|e| panic!("{tag}: vm: {e:?}"));
    vm.call("main", ())
        .unwrap_or_else(|e| panic!("{tag}: run: {e:?}"))
}

#[test]
fn consumer_local_record_shapes_match_across_the_lanes() {
    let dir = dir_lane();
    let zipped = packed_lane("full");
    let d = run(&dir, "dir");
    let b = run(&zipped, "source zip");
    assert_eq!(d, b, "the two lanes answer the same");
    assert_eq!(d, 22, "2 items * 10 + the second add's len");
}
