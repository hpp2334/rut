//! The declared-fill law: a declaration pair fills its vtable row. The
//! fill reads the emitted declaration table, never the boxing sites —
//! a type that declares `impl I` and NEVER statically crosses `I`'s
//! boundary still carries the row (every slot `Some` in the linked
//! program's `vtables`). The pins read `linked.vtables` directly
//! (row-level assertions; the runtime-behavior pins are the reflection
//! doors' own).

use rut_driver::Mode;

/// A declared conformer with NO interface-typed boundary anywhere: the
/// only call is the inherent static bind.
const PLAIN: &str = "\
interface Mark { fn tag(self) -> u32; }
struct S impl Mark { n: u32;
    pub fn tag(self) -> u32 { return self.n; }
}
offer fn main() -> u32 {
    let s = S { n: 7 };
    return s.tag();
}
";

/// A generic type whose declaration pairs substitute per instantiation:
/// `Flow<u32> impl IntoFlow<u32>` is a declared pair of its own — the
/// type never crosses `IntoFlow`'s boundary in this program.
const GENERIC: &str = "\
interface IntoFlow<E> { fn into(self) -> E; }
struct Flow<T> impl IntoFlow<T> { inner: T;
    pub fn new(v: T) -> Self { return Self { inner: v }; }
    pub fn into(self) -> T { return self.inner; }
}
offer fn main() -> u32 {
    let f = Flow<u32>::new(9);
    return f.into();
}
";

/// The exporter: a generic type AND its declared interface, exported
/// with a factory whose return type carries the instantiation.
const EXPORTER: &str = "\
pub interface Read2<T> { fn peek(self) -> u32; }
pub struct Src<T> impl Read2<T> { id: u32;
    pub fn new(v: u32) -> Self { return Self { id: v }; }
    pub fn peek(self) -> u32 { return self.id; }
}
pub fn make(v: u32) -> Src<i32> { return Src<i32>::new(v); }
";

/// The consumer: `Src<i32>` arrives from the exporter and is used
/// CONCRETELY only — no `Read2` boundary is ever spelled here. The
/// declaration pair (the exporter's own, mirrored by the consumer's
/// spelling) must still fill the row.
const CONSUMER: &str = "\
use exporter::{ Src, make };
offer fn main() -> i32 {
    let s: Src<i32> = make(4);
    return s.peek() as i32;
}
";

fn linked(modules: &[(&str, &str)]) -> rut_driver::Compiled {
    let mut program = rut_driver::Bundle::builder();
    for (spec, src) in modules {
        let heads: Vec<&str> = modules
            .iter()
            .map(|(s, _)| *s)
            .filter(|s| *s != *spec)
            .collect();
        program = program.pkg(
            rut_driver::Pkg::builder(spec, src, Mode::Impl)
                .manifest(rut_driver::Manifest::lib(spec, &heads))
                .build(),
        );
    }
    let (root, _) = modules.last().expect("root module");
    program = program.root(root);
    let compiled = rut_driver::Session::builder()
        .bundle(program.build())
        .build()
        .compile()
        .expect("the world links");
    assert!(
        compiled.graph.diags.is_empty(),
        "{:?}",
        compiled.graph.diags
    );
    compiled
}

fn iface_of(p: &rut_ir::program::Program, name: &str) -> Option<u32> {
    p.ifaces
        .iter()
        .position(|t| p.name_of(t.name) == name)
        .map(|i| i as u32)
}

fn type_of(p: &rut_ir::program::Program, name: &str) -> Option<rut_ir::types::TypeId> {
    // the `(scope, block) → (local, row)` walk; a row's id IS its
    // `TypeId::pack(scope, local)` pair
    p.types.blocks.iter().enumerate().find_map(|(s, b)| {
        let block = b.as_ref()?;
        block
            .rows
            .iter()
            .enumerate()
            .find(|(_, row)| p.interner.name(row.name) == name)
            .map(move |(l, _)| rut_ir::types::TypeId::pack(s as u16, l as u32))
    })
}

/// The slot of `member` (by index in the interface's declaration order)
/// on the global interface `gid`.
fn slot_of(p: &rut_ir::program::Program, gid: u32, midx: usize) -> Option<u32> {
    p.iface_slots
        .iter()
        .position(|&(r, m)| r == gid && m == midx as u32)
        .map(|s| s as u32)
}

#[test]
fn a_declared_pair_fills_without_a_crossing() {
    // `S` names `Mark` on its head and NOTHING ever boxes it as `Mark`:
    // the fill is declaration-driven, so the row answers all the same
    let compiled = linked(&[("app", PLAIN)]);
    let p = compiled.graph.program.expect("linked program");
    let Some(gid) = iface_of(&p, "Mark") else {
        panic!(
            "one global Mark interface: {:?}",
            p.ifaces
                .iter()
                .map(|t| p.name_of(t.name))
                .collect::<Vec<_>>()
        );
    };
    let slot = slot_of(&p, gid, 0).expect("Mark's tag slot");
    let ty = type_of(&p, "S").expect("S in the global table");
    let f = p.vtables[ty.scope_id() as usize][ty.local_id() as usize]
        .get(slot as usize)
        .and_then(|f| *f);
    assert!(
        f.is_some(),
        "a declared pair fills its row without any crossing: row {:?}",
        p.vtables[ty.scope_id() as usize][ty.local_id() as usize]
    );
}

#[test]
fn a_generic_instantiations_declared_pair_fills() {
    // `Flow<u32>` declares `impl IntoFlow<u32>`; the instantiation is a
    // declared pair of its own (the template's rows substitute per
    // argument) — the row fills even though no boundary is spelled
    let compiled = linked(&[("app", GENERIC)]);
    let p = compiled.graph.program.expect("linked program");
    let Some(gid) = iface_of(&p, "IntoFlow<u32>") else {
        panic!(
            "the applied interface: {:?}",
            p.ifaces
                .iter()
                .map(|t| p.name_of(t.name))
                .collect::<Vec<_>>()
        );
    };
    let slot = slot_of(&p, gid, 0).expect("IntoFlow's into slot");
    let ty = type_of(&p, "Flow<u32>").expect("the instantiation in the global table");
    let f = p.vtables[ty.scope_id() as usize][ty.local_id() as usize]
        .get(slot as usize)
        .and_then(|f| *f);
    assert!(
        f.is_some(),
        "`Flow<u32> impl IntoFlow<u32>` fills the instantiated pair's row: row {:?}",
        p.vtables[ty.scope_id() as usize][ty.local_id() as usize]
    );
}

#[test]
fn a_field_spelled_instantiation_fills_before_the_decl_validates() {
    // the instantiation mints in pass 1b (Store's field types resolve)
    // while `Src`'s impl list is still unvalidated (pass 2) — the
    // declaration backfills every already-minted instantiation when its
    // rows resolve, so the pair exists here with NO crossing anywhere
    let compiled = linked(&[(
        "app",
        "\
interface Read3<T> { fn peek(self) -> u32; }
struct Src<T> impl Read3<T> { id: u32;
    pub fn peek(self) -> u32 { return self.id; }
}
struct Store { s: Src<i32>; }
offer fn main() -> u32 {
    let st = Store { s: Src<i32> { id: 3 } };
    return st.s.peek();
}
",
    )]);
    let p = compiled.graph.program.expect("linked program");
    let Some(gid) = iface_of(&p, "Read3<i32>") else {
        panic!(
            "the applied interface: {:?}",
            p.ifaces
                .iter()
                .map(|t| p.name_of(t.name))
                .collect::<Vec<_>>()
        );
    };
    let slot = slot_of(&p, gid, 0).expect("Read3's peek slot");
    let ty = type_of(&p, "Src<i32>").expect("the instantiation in the global table");
    let f = p.vtables[ty.scope_id() as usize][ty.local_id() as usize]
        .get(slot as usize)
        .and_then(|f| *f);
    assert!(
        f.is_some(),
        "the pass-1b minted pair fills (the declaration backfills it): row {:?}",
        p.vtables[ty.scope_id() as usize][ty.local_id() as usize]
    );
}

#[test]
fn a_cross_package_declared_pair_fills() {
    // `Src<i32>` is the exporter's declared conformer; the consumer
    // never spells a `Read2` boundary — the exporter's declaration
    // pair (mirrored by the consumer's own spelling of the type) fills
    // the merged row
    let compiled = linked(&[("exporter", EXPORTER), ("app", CONSUMER)]);
    let p = compiled.graph.program.expect("linked program");
    let Some(gid) = iface_of(&p, "Read2<i32>") else {
        panic!(
            "the merged interface: {:?}",
            p.ifaces
                .iter()
                .map(|t| p.name_of(t.name))
                .collect::<Vec<_>>()
        );
    };
    let slot = slot_of(&p, gid, 0).expect("Read2's peek slot");
    let ty = type_of(&p, "Src<i32>").expect("the instantiation in the global table");
    let f = p.vtables[ty.scope_id() as usize][ty.local_id() as usize]
        .get(slot as usize)
        .and_then(|f| *f);
    assert!(
        f.is_some(),
        "the cross-package declared pair fills the merged row: row {:?}",
        p.vtables[ty.scope_id() as usize][ty.local_id() as usize]
    );
}
