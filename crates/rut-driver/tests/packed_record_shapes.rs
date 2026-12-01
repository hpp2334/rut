//! The record-element shape gate (task D — the packed program runs as
//! the source program runs):
//!
//! The parity pins in `generic_templates.rs` fence boot-prim shapes
//! (`Vec<i32>`) and pkg-row shapes (`HashSet<str>`) — the shapes whose
//! argument rows are boot-scoped or owner-visible. The shape the
//! todolist app spells is a CONSUMER-LOCAL record: `Vec<Todo>` where
//! `Todo` is the app's own struct — the element row is requester-scoped,
//! staged into the owner by the seed law, and the template materializer
//! bakes the array op's repr from the staged rows. This gate pins that
//! shape through BOTH lanes: the directory world (source bodies) and
//! the packed bundle whose closure was compiled at pack time (the
//! app's own generic instantiations riding its group binary's ledger),
//! compile clean, verify clean, and run to the same answer.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

mod common;
use common::{pack_bin_primed, write_lock};

use rut_driver::Mode;

/// The consumer-local record shape: `Todo` is the app's own struct, the
/// element of a pouch `Vec` — the `with_capacity` instantiation's array
/// is an array of `?Todo`, a requester-scoped opt row. The `Vec` rides a
/// FIELD of the app's own class, and `Vec::new()` is called from inside
/// a METHOD — the instantiation requested mid-class-compile.
const TODO_APP: &str = r#"
use pouch::{ Vec };

class Todo {
    title: str;
    done: bool;
}

class TodoList {
    items: Vec<Todo>;
    next_id: i32;
}

impl TodoList {
    fn new() -> Self {
        return Self { items: Vec::new(), next_id: 1 };
    }

    fn add(self, title: str) -> i32 {
        self.items.push(Todo { title: title, done: false });
        return self.items.len();
    }
}

entry fn main() -> i32 {
    let list = TodoList::new();
    list.add("a");
    let d = list.add("b");
    return d * 10 + list.items.len();
}
"#;

const POUCH_URL: &str = "https://fixtures.test/pouch.zip";

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn write(dir: &Path, name: &str, text: &str) {
    let p = dir.join(name);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, text).unwrap();
}

/// The app as a project dir: manifest naming pouch (url row) + source.
fn app_dir(tag: &str) -> rut_testkit::Scratch {
    let dir = rut_testkit::Scratch::new(&format!("packed-record-{tag}"));
    write(
        &dir,
        "rut.jsonc",
        &format!(r#"{{ "name": "app", "deps": {{ "pouch": {{ "url": "{POUCH_URL}" }} }} }}"#),
    );
    write(&dir, "src/mod.rut", TODO_APP);
    dir
}

/// The dir lane: pouch mounts as source, the app compiles beside it.
fn dir_lane() -> rut_driver::GraphOutput {
    let pouch = rut_native::dir_pkgs(&repo().join("rut/pouch"))
        .expect("mount the dir pkg")
        .pkgs()
        .to_vec();
    let program = pouch
        .into_iter()
        .fold(rut_driver::Bundle::builder(), |b, p| b.pkg(p))
        .pkg(
            rut_driver::Pkg::builder("app", TODO_APP, Mode::Impl)
                .manifest(rut_driver::Manifest::lib("app", &["pouch"]))
                .build(),
        )
        .build();
    compile(program)
}

/// The packed lane: the whole closure (app + pouch) compiled at pack
/// time (pouch rides as the source zip the std cut serves), parsed
/// back, compiled, run.
fn packed_lane(tag: &str) -> rut_driver::GraphOutput {
    let pouch_bytes =
        std::fs::read(repo().join("dist/std/pouch.zip")).expect("read dist/std/pouch.zip");
    let mut map = BTreeMap::new();
    map.insert(POUCH_URL.to_string(), pouch_bytes);
    let app = app_dir(tag);
    write_lock(&app, &map);
    let bytes = pack_bin_primed(&app, &map).expect("pack the app closure");
    let program = rut_driver::Bundle::parse(&bytes).expect("parse the packed closure");
    compile(program)
}

fn compile(program: rut_driver::Bundle) -> rut_driver::GraphOutput {
    let c = rut_driver::Session::builder()
        .bundle(program)
        .entrypoint("app")
        .build()
        .compile()
        .expect("the consumer compiles");
    assert!(
        c.graph.diags.is_empty(),
        "diags:\n{}",
        c.graph
            .diags
            .iter()
            .map(|d| d.msg.clone())
            .collect::<Vec<_>>()
            .join("\n")
    );
    c.graph
}

fn run(graph: &rut_driver::GraphOutput, tag: &str) -> i32 {
    let prog = graph.program.clone().expect("linked");
    let flat = rut_core::link::flatten(prog);
    rut_vm::verify::verify(&flat).unwrap_or_else(|e| panic!("{tag}: verify: {e}"));
    let mut vm = rut_vm::interp::Vm::builder()
        .program(std::rc::Rc::new(flat))
        .limits(rut_vm::interp::Limits {
            fuel: Some(50_000_000),
            heap_limit_bytes: Some(64 * 1024 * 1024),
            interrupt_every: 1024,
        })
        .build()
        .unwrap_or_else(|e| panic!("{tag}: vm: {e:?}"));
    vm.call("main", ())
        .unwrap_or_else(|e| panic!("{tag}: run: {e:?}"))
}

#[test]
fn consumer_local_record_shapes_match_across_the_lanes() {
    let dir = dir_lane();
    let bundle = packed_lane("full");
    let d = run(&dir, "dir");
    let b = run(&bundle, "bundle");
    assert_eq!(d, b, "the two lanes answer the same");
    assert_eq!(d, 22, "2 items * 10 + the second add's len");
}
