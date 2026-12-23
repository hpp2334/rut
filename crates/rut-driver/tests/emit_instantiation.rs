//! Phase 9's pin: an instantiation is emitted where it is met, beside
//! its owner. A consumer that meets a foreign generic asks the graph's
//! emitter; the emitted body joins a unit that follows its owner in
//! link order, and consumer and unit name the one row.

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

/// Every `(scope, local, row)` in the linked table.
fn row_hits(p: &Program, name: &str) -> Vec<(u16, u32, TypeId)> {
    let mut out = Vec::new();
    for (s, b) in p.types.blocks.iter().enumerate() {
        let Some(blk) = b else { continue };
        for (l, row) in blk.rows.iter().enumerate() {
            if row.name.text.as_ref() == name {
                let s = s as u16;
                out.push((s, l as u32, TypeId::pack(s, l as u32)));
            }
        }
    }
    out
}

fn one_row(p: &Program, name: &str) -> TypeId {
    let hits = row_hits(p, name);
    assert_eq!(hits.len(), 1, "one row named `{name}`: {hits:?}");
    hits[0].2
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

fn block_count(p: &Program) -> usize {
    p.types.blocks.iter().flatten().count()
}

const PAIR: &str = r#"
pub struct Pair<A, B> {
    pub fst: A;
    pub snd: B;
    pub fn first(self) -> A {
        return self.fst;
    }
}
"#;

const PAIR_MARKER: &str = r#"
pub struct Pair<A, B> {
    pub fst: A;
    pub snd: B;
    pub fn first(self) -> A {
        return self.fst;
    }
}
pub fn marker() -> i64 {
    return 1;
}
"#;

const APP_PAIR: &str = r#"
use pairz::{ Pair };
pub struct AppMark { pub n: i64 }
offer fn main() -> i64 {
    let p = Pair<i64, str> { fst: 40, snd: "x" };
    return p.first() + 2;
}
"#;

/// The owner compiles once: its cold program has the same functions
/// (plus the unit and consumer bodies) and the same export row.
#[test]
fn the_owner_compiles_once() {
    // the same world shape (owner as a dependency of a root `app`), the
    // cold root never instantiating: owner's program is byte-identical
    const PASSIVE: &str = r#"
use pairz::{ Pair };
pub struct AppMark { pub n: i64 }
offer fn main() -> i64 {
    return 3;
}
"#;
    let cold = linked(world_graph("app", PASSIVE, &[("pairz", PAIR_MARKER, &[])]));
    let warm = linked(world_graph("app", APP_PAIR, &[("pairz", PAIR_MARKER, &[])]));
    assert_eq!(
        cold.funcs.len() + 1,
        warm.funcs.len(),
        "the owner's funcs plus the unit body and the consumer's one main"
    );
    let cold_pair = cold
        .exports
        .type_exports
        .iter()
        .find(|t| t.name.text.as_ref() == "Pair")
        .expect("owner exports Pair");
    let warm_pair = warm
        .exports
        .type_exports
        .iter()
        .find(|t| t.name.text.as_ref() == "Pair")
        .expect("owner exports Pair");
    assert_eq!(
        (
            cold_pair.name.text.as_ref(),
            &cold_pair.module,
            cold_pair.local,
            cold_pair.is_generic,
            cold_pair.scope,
            cold_pair
                .params
                .iter()
                .map(|p| p.text.to_string())
                .collect::<Vec<_>>(),
            &cold_pair.impls,
            cold_pair.linkage,
        ),
        (
            warm_pair.name.text.as_ref(),
            &warm_pair.module,
            warm_pair.local,
            warm_pair.is_generic,
            warm_pair.scope,
            warm_pair
                .params
                .iter()
                .map(|p| p.text.to_string())
                .collect::<Vec<_>>(),
            &warm_pair.impls,
            warm_pair.linkage,
        ),
        "the owner's export row is unchanged"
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
    // the unit is one new scope beyond the three packages + boot, and
    // the consumer's own block carries no copy of the instantiated row
    assert_eq!(
        block_count(&p),
        5,
        "boot + builtin + owner + app + one unit"
    );
    let app_scope = row_hits(&p, "AppMark")[0].0;
    let owner_scope = one_row(&p, "Pair").scope_id();
    let unit_ty = one_row(&p, "Pair<i64, str>");
    let unit_scope = unit_ty.scope_id();
    assert!(
        unit_scope > app_scope && unit_scope > owner_scope,
        "the emitted row lives in the unit's own scope: {unit_scope} (app {app_scope}, owner {owner_scope})"
    );
    assert!(
        row_hits(&p, "Pair<i64, str>")
            .iter()
            .all(|(s, _, _)| *s != app_scope),
        "no copy in the consumer's own block"
    );
    // the unit follows its owner: owner's func, then the unit body,
    // then the consumer's main
    let marker = fn_index(&p, "marker");
    let body = fn_index(&p, "first");
    let main = fn_index(&p, "main");
    assert!(
        marker < body && body < main,
        "owner ({marker}) < unit body ({body}) < consumer ({main})"
    );
    assert_eq!(run_i64(p, "main"), 42);
}

#[test]
fn a_consumer_declared_argument_crosses_as_a_carried_block() {
    const BAG: &str = r#"
pub struct Bag<T> {
    pub v: T;
    pub fn get(self) -> T {
        return self.v;
    }
}
"#;
    const APP: &str = r#"
use bagz::{ Bag };
pub struct Task { pub n: i64 }
offer fn main() -> i64 {
    let b = Bag<Task> { v: Task { n: 7 } };
    return b.get().n + 35;
}
"#;
    let p = linked(world_graph("app", APP, &[("bagz", BAG, &[])]));
    let task = one_row(&p, "Task");
    assert_eq!(
        task.scope_id() as usize,
        1,
        "Task stays the consumer's own row"
    );
    let inst = one_row(&p, "Bag<Task>");
    assert!(
        inst.scope_id() > task.scope_id(),
        "Bag<Task> lives in the unit"
    );
    let bag = one_row(&p, "Bag");
    let TyKind::Struct { fields } = &p.types.type_at(inst).kind else {
        panic!("Bag<Task> is a struct row");
    };
    assert!(
        fields.iter().any(|f| f.ty == task),
        "the unit's Bag<Task> row names the carried Task row: {fields:?}"
    );
    assert!(bag.scope_id() == 2, "Bag template stays owner's row");
    assert_eq!(run_i64(p, "main"), 42);
}

#[test]
fn a_body_emitted_in_a_unit_may_ask_for_another() {
    const ECHO: &str = r#"
pub fn echo<T>(x: T) -> T {
    return x;
}
pub fn echo_marker() -> i64 {
    return 2;
}
"#;
    const WRAP: &str = r#"
use echo::{ echo };
pub struct Wrap<T> {
    pub v: T;
    pub fn unwrapped(self) -> T {
        return echo<T>(self.v);
    }
}
pub fn wrap_marker() -> i64 {
    return 1;
}
"#;
    const APP: &str = r#"
use wrap::{ Wrap };
offer fn main() -> i64 {
    let w = Wrap<i64> { v: 40 };
    return w.unwrapped() + 2;
}
"#;
    let p = linked(world_graph(
        "app",
        APP,
        &[("wrap", WRAP, &["echo"]), ("echo", ECHO, &[])],
    ));
    // each owner's unit follows it: echo marker, echo body, wrap marker,
    // wrap body, app main
    let em = fn_index(&p, "echo_marker");
    let eb = fn_index(&p, "echo");
    let wm = fn_index(&p, "wrap_marker");
    let wb = fn_index(&p, "unwrapped");
    let main = fn_index(&p, "main");
    assert!(
        em < eb && eb < wm && wm < wb && wb < main,
        "units follow their own owners: echo_marker {em}, echo {eb}, wrap_marker {wm}, unwrapped {wb}, main {main}"
    );
    assert_eq!(run_i64(p, "main"), 42);
}

#[test]
fn nothing_is_filed() {
    const LEFT: &str = r#"
pub struct Left<T> {
    pub v: T;
    pub fn left(self) -> T { return self.v; }
}
"#;
    const RIGHT: &str = r#"
pub struct Right<T> {
    pub v: T;
    pub fn right(self) -> T { return self.v; }
}
"#;
    const APP: &str = r#"
use left::{ Left };
use right::{ Right };
pub struct AppMark { pub n: i64 }
offer fn main() -> i64 {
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
    // boot + builtin + app + left + right + two units
    assert_eq!(
        block_count(&p),
        7,
        "both units are laid beside their owners"
    );
    let main = fn_index(&p, "main");
    let left = fn_index(&p, "left");
    let right = fn_index(&p, "right");
    assert!(
        left < main && right < main,
        "both unit bodies exist before the consumer returns"
    );
    assert_eq!(
        one_row(&p, "Left<i64>").scope_id(),
        one_row(&p, "Right<i64>").scope_id() - 1
    );
    assert_eq!(run_i64(p, "main"), 42);
}

#[test]
fn a_generic_cycle_is_refused_by_name() {
    const REC: &str = r#"
pub struct Rec<T> {
    pub v: T;
    pub fn go(self) -> i64 {
        let r = Rec<Rec<T>> { v: self };
        return r.go();
    }
}
"#;
    const APP: &str = r#"
use recz::{ Rec };
offer fn main() -> i64 {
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
use pairz::{ Pair };
pub struct Holder { pub p: Pair<i64, str> }
offer fn main() -> i64 {
    let h = Holder { p: Pair<i64, str> { fst: 40, snd: "x" } };
    return h.p.first() + 2;
}
"#;
    let p = linked(world_graph("app", APP, &[("pairz", PAIR, &[])]));
    let holder = one_row(&p, "Holder");
    let holder_scope = holder.scope_id();
    let unit_ty = one_row(&p, "Pair<i64, str>");
    assert!(unit_ty.scope_id() > holder_scope, "the row is the unit's");
    assert!(
        row_hits(&p, "Pair<i64, str>")
            .iter()
            .all(|(s, _, _)| *s != holder_scope),
        "no Pair<i64, str> row in the consumer's own block"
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
        "Holder's row names the unit's instantiated row"
    );
    assert_eq!(run_i64(p, "main"), 42);
}

#[test]
fn consumer_and_unit_name_one_row() {
    const APP1: &str = r#"
use pairz::{ Pair };
pub struct App1Mark { pub n: i64 }
pub fn from_app1() -> i64 {
    let p = Pair<i64, str> { fst: 40, snd: "x" };
    return p.first();
}
"#;
    const APP2: &str = r#"
use pairz::{ Pair };
use app1::{ from_app1 };
pub struct App2Mark { pub n: i64 }
offer fn main() -> i64 {
    let p = Pair<i64, str> { fst: 0, snd: "y" };
    return p.first() + from_app1() + 2;
}
"#;
    let p = linked(world_graph(
        "app2",
        APP2,
        &[("app1", APP1, &["pairz"]), ("pairz", PAIR, &[])],
    ));
    // boot + builtin + app2 + app1 + pairz + ONE unit (the second
    // consumer hit the existing row and ran no emission)
    assert_eq!(block_count(&p), 6, "exactly one emitted unit");
    let rows = row_hits(&p, "Pair<i64, str>");
    assert_eq!(rows.len(), 1, "one row spelled Pair<i64, str>: {rows:?}");
    let unit_scope = rows[0].2.scope_id();
    for marker in ["App1Mark", "App2Mark"] {
        let scope = one_row(&p, marker).scope_id();
        assert!(unit_scope > scope, "unit scope is beyond every package");
    }
    assert_eq!(run_i64(p, "main"), 42);
}

#[test]
fn the_owner_s_own_row_is_the_instantiation_s() {
    const OWNER: &str = r#"
pub struct Pair<A, B> {
    pub fst: A;
    pub snd: B;
}
pub fn make() -> Pair<i64, str> {
    return Pair<i64, str> { fst: 40, snd: "x" };
}
pub fn marker() -> i64 { return 1; }
"#;
    const APP: &str = r#"
use pairz::{ make };
pub struct AppMark { pub n: i64 }
offer fn main() -> i64 {
    let p = make();
    return p.fst + 2;
}
"#;
    let p = linked(world_graph("app", APP, &[("pairz", OWNER, &[])]));
    // no emitted unit: boot + builtin + app + owner
    assert_eq!(block_count(&p), 4, "the owner's own row needs no unit");
    let owner_scope = one_row(&p, "Pair").scope_id();
    let inst = one_row(&p, "Pair<i64, str>");
    assert_eq!(
        inst.scope_id(),
        owner_scope,
        "the consumer was handed the owner's own row"
    );
    assert_eq!(run_i64(p, "main"), 42);
}

#[test]
fn an_anonymous_row_is_reminted_at_the_door() {
    const BAG: &str = r#"
pub struct Bag<T> {
    pub v: T;
    pub fn get(self) -> T {
        return self.v;
    }
}
"#;
    const APP: &str = r#"
use bagz::{ Bag };
pub struct Buf { pub xs: [i64] }
offer fn main() -> i64 {
    let b = Bag<Buf> { v: Buf { xs: [40, 2] } };
    let out = b.get();
    return out.xs[0] + out.xs[1];
}
"#;
    let p = linked(world_graph("app", APP, &[("bagz", BAG, &[])]));
    let unit_ty = one_row(&p, "Bag<Buf>");
    let unit_scope = unit_ty.scope_id();
    // the unit carries the consumer's Buf row and a freshly minted
    // anonymous array row in its own block
    let arr_hits = row_hits(&p, "Array<i64>");
    assert!(
        arr_hits.iter().any(|(s, _, _)| *s == unit_scope),
        "the unit re-mints the anonymous array row in its own block: {arr_hits:?}"
    );
    let app_scope = one_row(&p, "Buf").scope_id();
    assert!(
        arr_hits.iter().any(|(s, _, _)| *s == app_scope),
        "the consumer keeps its own anonymous array row: {arr_hits:?}"
    );
    assert_eq!(run_i64(p, "main"), 42);
}
