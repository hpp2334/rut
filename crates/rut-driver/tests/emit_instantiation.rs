//! The instantiation pins: an instantiation is emitted where it is met,
//! compiled once in its OWNER's name world over the ONE table. A
//! consumer that meets a foreign generic asks the graph's emitter and
//! is answered the owner's row id and the one body's fid — consumer and
//! owner name the one row.

use rut_ir::program::Program;
use rut_ir::types::{TyKind, TypeId};

fn graph_of(c: Result<rut_driver::Compiled, rut_driver::RunError>) -> rut_compiler::GraphOutput {
    match c {
        Ok(c) => c.graph,
        Err(e) => rut_compiler::GraphOutput {
            diags: vec![rut_ast::lexer::diag::Diag::new(
                rut_ast::lexer::span::Span::new(0, 0),
                e.msg,
            )],
            program: None,
        },
    }
}

/// One world: `root` last, `pkgs` each with the dependency heads its
/// manifest declares.
fn world_graph(
    root: &str,
    root_src: &str,
    pkgs: &[(&str, &str, &[&str])],
) -> rut_compiler::GraphOutput {
    let names: Vec<&str> = pkgs.iter().map(|(n, _, _)| *n).collect();
    let mut program = rut_driver::BundleBuilder::module(root, root_src)
        .manifest(rut_driver::Manifest::lib(root, &names));
    for (name, src, deps) in pkgs {
        program = program.pkg(
            rut_driver::Pkg::builder(name, src)
                .manifest(rut_driver::Manifest::lib(name, deps))
                .build(),
        );
    }
    graph_of(
        rut_driver::Session::builder()
            .bundle(program.build())
            .build()
            .compile(),
    )
}

fn linked(out: rut_compiler::GraphOutput) -> Program {
    assert!(out.diags.is_empty(), "{:?}", out.diags);
    out.program.expect("linked program")
}

fn run_i64(p: Program, offer: &str) -> i64 {
    let mut vm = rut_vm::interp::Vm::builder()
        .program(std::rc::Rc::new(p))
        .limits(rut_vm::interp::Limits {
            fuel: Some(2_000_000),
            heap_limit_bytes: Some(8 * 1024 * 1024),
        })
        .hosts(rut_vm::interp::HostRegistry::new())
        .build()
        .expect("vm");
    vm.call::<_, i64>(offer, ()).expect("run")
}

/// Every row id whose row is named `name` — the one table's row walk
/// (a row's id IS its index).
fn row_hits(p: &Program, name: &str) -> Vec<TypeId> {
    p.types
        .rows
        .iter()
        .enumerate()
        .filter(|(_, row)| row.name.text.as_ref() == name)
        .map(|(i, _)| TypeId::from_bits(i as u32))
        .collect()
}

fn one_row(p: &Program, name: &str) -> TypeId {
    let hits = row_hits(p, name);
    assert_eq!(hits.len(), 1, "one row named `{name}`: {hits:?}");
    hits[0]
}

fn fn_index(p: &Program, name: &str) -> usize {
    p.funcs
        .iter()
        .position(|f| f.name.as_ref() == name)
        .unwrap_or_else(|| {
            panic!(
                "no fn named `{name}` in {:?}",
                p.funcs.iter().map(|f| f.name.as_ref()).collect::<Vec<_>>()
            )
        })
}

const PAIR: &str = r#"
export struct Pair<A, B> {
    public fst: A;
    public snd: B;
    public function first(self) -> A {
        return self.fst;
    }
}
"#;

const PAIR_MARKER: &str = r#"
export struct Pair<A, B> {
    public fst: A;
    public snd: B;
    public function first(self) -> A {
        return self.fst;
    }
}
export function marker() -> i64 {
    return 1;
}
"#;

const APP_PAIR: &str = r#"
import { Pair } from "pairz";
export struct AppMark { public n: i64 }
offer function main() -> i64 {
    let p = Pair<i64, str> { fst: 40, snd: "x" };
    return p.first() + 2;
}
"#;

/// The owner compiles once: its cold program has the same functions
/// (the warm world adds exactly the emitted body) and the same type row.
#[test]
fn the_owner_compiles_once() {
    // the same world shape (owner as a dependency of a root `app`), the
    // cold root never instantiating: owner's program is byte-identical
    const PASSIVE: &str = r#"
import { Pair } from "pairz";
export struct AppMark { public n: i64 }
offer function main() -> i64 {
    return 3;
}
"#;
    let cold = linked(world_graph("app", PASSIVE, &[("pairz", PAIR_MARKER, &[])]));
    let warm = linked(world_graph("app", APP_PAIR, &[("pairz", PAIR_MARKER, &[])]));
    assert_eq!(
        cold.funcs.len() + 1,
        warm.funcs.len(),
        "the owner's funcs plus the one emitted body"
    );
    // the owner's row, through the behavior: ONE row named `Pair` in
    // each program, shape-identical between the cold and warm compiles
    // (field NAME ids ride each compile's own intern order; the
    // structure — names' text, field types, visibility — is the record)
    // — the owner's row is the record, the consumer's ask names it
    let cold_pair = one_row(&cold, "Pair");
    let warm_pair = one_row(&warm, "Pair");
    let shape = |p: &Program, id: TypeId| {
        let row = p.types.type_at(id);
        let TyKind::Struct { fields } = &row.kind else {
            panic!("Pair is a struct row: {:?}", row.kind);
        };
        (
            row.name.text.to_string(),
            row.inst.clone(),
            fields
                .iter()
                .map(|f| (f.name.text.to_string(), f.ty, f.vis, f.is_const))
                .collect::<Vec<_>>(),
        )
    };
    assert_eq!(
        shape(&cold, cold_pair),
        shape(&warm, warm_pair),
        "the owner's Pair row is unchanged"
    );
    assert_eq!(fn_index(&warm, "marker"), fn_index(&cold, "marker"));
    assert_eq!(
        cold.funcs[fn_index(&cold, "marker")].code,
        warm.funcs[fn_index(&warm, "marker")].code,
        "the owner's body is byte-identical"
    );
}

#[test]
fn an_instantiated_body_is_emitted_beside_its_owner() {
    let p = linked(world_graph("app", APP_PAIR, &[("pairz", PAIR_MARKER, &[])]));
    // the instantiation is ONE row, program-wide, minted in the owner's
    // name world where the consumer's ask met it — beyond every row the
    // packages' own compiles laid (the owner's template `Pair`, the
    // consumer's `AppMark`)
    let app_mark = one_row(&p, "AppMark");
    let pair = one_row(&p, "Pair");
    let inst = one_row(&p, "Pair<i64, str>");
    assert!(
        inst.as_bits() > pair.as_bits() && inst.as_bits() > app_mark.as_bits(),
        "the instantiated row mints at the ask, past the packages' own rows: {} (pair {}, app {})",
        inst.as_bits(),
        pair.as_bits(),
        app_mark.as_bits()
    );
    // function order is compile order: the owner's marker first, the
    // consumer's main (whose body met the ask), then the emitted body
    let marker = fn_index(&p, "marker");
    let body = fn_index(&p, "first");
    let main = fn_index(&p, "main");
    assert!(
        marker < main && main < body,
        "compile order: marker ({marker}) < main ({main}) < the emitted body ({body})"
    );
    assert_eq!(run_i64(p, "main"), 42);
}

#[test]
fn a_body_emitted_for_a_consumer_may_ask_for_another() {
    const ECHO: &str = r#"
export function echo<T>(x: T) -> T {
    return x;
}
export function echo_marker() -> i64 {
    return 2;
}
"#;
    const WRAP: &str = r#"
import { echo } from "echo";
export struct Wrap<T> {
    public v: T;
    public function unwrapped(self) -> T {
        return echo<T>(self.v);
    }
}
export function wrap_marker() -> i64 {
    return 1;
}
"#;
    const APP: &str = r#"
import { Wrap } from "wrap";
offer function main() -> i64 {
    let w = Wrap<i64> { v: 40 };
    return w.unwrapped() + 2;
}
"#;
    let p = linked(world_graph(
        "app",
        APP,
        &[("wrap", WRAP, &["echo"]), ("echo", ECHO, &[])],
    ));
    // compile order: each owner's own bodies first (echo's marker, then
    // wrap's — the owners compile in topo order), then the consumer's
    // main, then the emitted bodies in RESERVATION order — the outer
    // ask (`unwrapped`) reserves before its own nested ask (`echo`)
    let em = fn_index(&p, "echo_marker");
    let wm = fn_index(&p, "wrap_marker");
    let wb = fn_index(&p, "unwrapped");
    let eb = fn_index(&p, "echo");
    let main = fn_index(&p, "main");
    assert!(
        em < wm && wm < main && main < wb && wb < eb,
        "owners first, the consumer's body, then the asks' bodies outer-to-inner: echo_marker {em}, wrap_marker {wm}, main {main}, unwrapped {wb}, echo {eb}"
    );
    assert_eq!(run_i64(p, "main"), 42);
}

#[test]
fn nothing_is_filed() {
    const LEFT: &str = r#"
export struct Left<T> {
    public v: T;
    public function left(self) -> T { return self.v; }
}
"#;
    const RIGHT: &str = r#"
export struct Right<T> {
    public v: T;
    public function right(self) -> T { return self.v; }
}
"#;
    const APP: &str = r#"
import { Left } from "left";
import { Right } from "right";
export struct AppMark { public n: i64 }
offer function main() -> i64 {
    let a = Left<i64> { v: 20 };
    let b = Right<i64> { v: 22 };
    return a.left() + b.right();
}
"#;
    let p = linked(world_graph(
        "app",
        APP,
        &[("left", LEFT, &[]), ("right", RIGHT, &[])],
    ));
    // nothing is filed into the consumer: each instantiation is ONE
    // row, program-wide, minted where its ask was met — the type asks
    // fire in body order
    let left = one_row(&p, "Left<i64>");
    let right = one_row(&p, "Right<i64>");
    assert!(
        left.as_bits() < right.as_bits(),
        "the asks minted in body order: Left<i64> {} < Right<i64> {}",
        left.as_bits(),
        right.as_bits()
    );
    // compile order: the consumer's main (which met both asks), then
    // the two emitted bodies in the order the body asks fired
    let main = fn_index(&p, "main");
    let left_fn = fn_index(&p, "left");
    let right_fn = fn_index(&p, "right");
    assert!(
        main < left_fn && left_fn < right_fn,
        "both bodies emit after the consumer's own, in ask order: main {main}, left {left_fn}, right {right_fn}"
    );
    assert_eq!(run_i64(p, "main"), 42);
}

#[test]
fn a_generic_cycle_is_refused_by_name() {
    const REC: &str = r#"
export struct Rec<T> {
    public v: T;
    public function go(self) -> i64 {
        let r = Rec<Rec<T>> { v: self };
        return r.go();
    }
}
"#;
    const APP: &str = r#"
import { Rec } from "recz";
offer function main() -> i64 {
    let r = Rec<i64> { v: 1 };
    return r.go();
}
"#;
    let out = world_graph("app", APP, &[("recz", REC, &[])]);
    assert!(out.program.is_none(), "the cycle must refuse");
    assert_eq!(
        out.diags.len(),
        1,
        "exactly one diagnostic: {:?}",
        out.diags.iter().map(|d| &d.msg).collect::<Vec<_>>()
    );
    let msg = &out.diags[0].msg;
    assert!(
        msg.contains("cycle") && msg.contains("go"),
        "the diagnostic names the declaration that closes the cycle: {msg}"
    );
}

#[test]
fn a_type_met_in_declare_is_asked_for() {
    const APP: &str = r#"
import { Pair } from "pairz";
export struct Holder { public p: Pair<i64, str> }
offer function main() -> i64 {
    let h = Holder { p: Pair<i64, str> { fst: 40, snd: "x" } };
    return h.p.first() + 2;
}
"#;
    let p = linked(world_graph("app", APP, &[("pairz", PAIR, &[])]));
    let holder = one_row(&p, "Holder");
    let unit_ty = one_row(&p, "Pair<i64, str>");
    assert!(
        unit_ty.as_bits() > holder.as_bits(),
        "the ask fires where the type is met — the field's own row resolves after Holder's: {} vs {}",
        unit_ty.as_bits(),
        holder.as_bits()
    );
    let TyKind::Struct { fields } = &p.types.type_at(holder).kind else {
        panic!("Holder is a struct");
    };
    let field = fields
        .iter()
        .find(|f| f.name.text.as_ref() == "p")
        .expect("Holder.p");
    assert_eq!(
        field.ty, unit_ty,
        "Holder's row names the one instantiated row"
    );
    assert_eq!(run_i64(p, "main"), 42);
}

#[test]
fn consumer_and_owner_name_one_row() {
    const APP1: &str = r#"
import { Pair } from "pairz";
export struct App1Mark { public n: i64 }
export function from_app1() -> i64 {
    let p = Pair<i64, str> { fst: 40, snd: "x" };
    return p.first();
}
"#;
    const APP2: &str = r#"
import { Pair } from "pairz";
import { from_app1 } from "app1";
export struct App2Mark { public n: i64 }
offer function main() -> i64 {
    let p = Pair<i64, str> { fst: 0, snd: "y" };
    return p.first() + from_app1() + 2;
}
"#;
    let p = linked(world_graph(
        "app2",
        APP2,
        &[("app1", APP1, &["pairz"]), ("pairz", PAIR, &[])],
    ));
    // the second consumer hit the existing row and ran no emission:
    // ONE row named `Pair<i64, str>` program-wide, and it is the row
    // the owner's name world minted at the FIRST ask (past the owner's
    // own rows, before the second consumer's)
    let rows = row_hits(&p, "Pair<i64, str>");
    assert_eq!(rows.len(), 1, "one row spelled Pair<i64, str>: {rows:?}");
    let inst = rows[0];
    let app1_mark = one_row(&p, "App1Mark");
    let app2_mark = one_row(&p, "App2Mark");
    assert!(
        inst.as_bits() > app1_mark.as_bits(),
        "the row minted at the first consumer's ask (past app1's own rows): {} vs {}",
        inst.as_bits(),
        app1_mark.as_bits()
    );
    assert!(
        inst.as_bits() < app2_mark.as_bits(),
        "the second consumer compiled against the existing row: {} vs {}",
        inst.as_bits(),
        app2_mark.as_bits()
    );
    assert_eq!(run_i64(p, "main"), 42);
}

#[test]
fn the_owner_s_own_row_is_the_instantiation_s() {
    const OWNER: &str = r#"
export struct Pair<A, B> {
    public fst: A;
    public snd: B;
}
export function make() -> Pair<i64, str> {
    return Pair<i64, str> { fst: 40, snd: "x" };
}
export function marker() -> i64 { return 1; }
"#;
    const APP: &str = r#"
import { make } from "pairz";
export struct AppMark { public n: i64 }
offer function main() -> i64 {
    let p = make();
    return p.fst + 2;
}
"#;
    let p = linked(world_graph("app", APP, &[("pairz", OWNER, &[])]));
    let inst = one_row(&p, "Pair<i64, str>");
    let app_mark = one_row(&p, "AppMark");
    assert!(
        inst.as_bits() < app_mark.as_bits(),
        "the consumer was handed the owner's own row — minted in the owner's compile, before the consumer's: {} vs {}",
        inst.as_bits(),
        app_mark.as_bits()
    );
    assert_eq!(run_i64(p, "main"), 42);
}
