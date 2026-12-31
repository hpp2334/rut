//! The declared-fill law: a declared conformer fills its vtable row even
//! when the program never statically crosses the interface boundary.
//! Pins here are behavior-level: each declared conformance runs and
//! answers the member's value.

mod common;
use common as rut_vm;

fn run_main(modules: &[(&str, &str)]) -> i64 {
    let mut program = rut_driver::Bundle::builder();
    for (spec, src) in modules {
        let is_root = modules.last().map(|(s, _)| *s) == Some(*spec);
        let heads: Vec<&str> = if is_root {
            modules
                .iter()
                .map(|(s, _)| *s)
                .filter(|s| *s != *spec)
                .collect()
        } else {
            Vec::new()
        };
        program = program.pkg(
            rut_driver::Pkg::builder(spec, src)
                .manifest(rut_driver::Manifest::lib(spec, &heads))
                .build(),
        );
    }
    let (root, _) = modules.last().expect("root module");
    let program = program.root(root).build();
    let limits = rut_vm::interp::Limits::default();
    let mut vm = common::boot_program(program, limits, None);
    vm.call::<_, i64>("main", ()).expect("run")
}

const PLAIN: &str = "\
interface Mark { function tag(self) -> uint32; }
struct S implement Mark { n: uint32;
    public function tag(self) -> uint32 { return self.n; }
}
offer function main() -> uint32 {
    let s = S { n: 7 };
    return s.tag();
}
";

const GENERIC: &str = "\
interface IntoFlow<E> { function into(self) -> E; }
struct Flow<T> implement IntoFlow<T> { inner: T;
    public function new(v: T) -> Self { return Self { inner: v }; }
    public function into(self) -> T { return self.inner; }
}
offer function main() -> uint32 {
    let f = Flow::<uint32>::new(9);
    return f.into();
}
";

const EXPORTER: &str = "\
export interface Read2<T> { function peek(self) -> uint32; }
export struct Src<T> implement Read2<T> { id: uint32;
    public function new(v: uint32) -> Self { return Self { id: v }; }
    public function peek(self) -> uint32 { return self.id; }
}
export function make(v: uint32) -> Src<int32> { return Src::<int32>::new(v); }
";

const CONSUMER: &str = "\
import { Src, make } from \"exporter\";
offer function main() -> int32 {
    let s: Src<int32> = make(4);
    return s.peek() as int32;
}
";

#[test]
fn a_declared_pair_fills_without_a_crossing() {
    assert_eq!(run_main(&[("app", PLAIN)]), 7);
}

#[test]
fn a_generic_instantiations_declared_pair_fills() {
    assert_eq!(run_main(&[("app", GENERIC)]), 9);
}

#[test]
fn a_field_spelled_instantiation_fills_before_the_decl_validates() {
    assert_eq!(
        run_main(&[(
            "app",
            "\
interface Read3<T> { function peek(self) -> uint32; }
struct Src<T> implement Read3<T> { id: uint32;
    public function peek(self) -> uint32 { return self.id; }
}
struct Store { s: Src<int32>; }
offer function main() -> uint32 {
    let st = Store { s: Src::<int32> { id: 3 } };
    return st.s.peek();
}
"
        )]),
        3
    );
}

#[test]
fn a_cross_package_declared_pair_fills() {
    assert_eq!(run_main(&[("exporter", EXPORTER), ("app", CONSUMER)]), 4);
}
