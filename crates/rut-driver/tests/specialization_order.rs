//! The instantiation pins: generic bodies lower where asked and the
//! Linker keeps one body per key — behavior-level pins through the
//! public driver and the engine.

mod common;
use common as rut_vm;

fn world_program(
    root: &str,
    root_src: &str,
    pkgs: &[(&str, &str, &[&str])],
) -> (rut_driver::Bundle, Vec<String>) {
    let names: Vec<String> = pkgs.iter().map(|(n, _, _)| n.to_string()).collect();
    let mut program = rut_driver::BundleBuilder::module(root, root_src).manifest(
        rut_driver::Manifest::lib(root, &names.iter().map(String::as_str).collect::<Vec<_>>()),
    );
    for (name, src, deps) in pkgs {
        program = program.pkg(
            rut_driver::Pkg::builder(name, src)
                .manifest(rut_driver::Manifest::lib(name, deps))
                .build(),
        );
    }
    (program.build(), names)
}

fn run_world(root: &str, root_src: &str, pkgs: &[(&str, &str, &[&str])], offer: &str) -> i64 {
    let (program, _) = world_program(root, root_src, pkgs);
    let limits = rut_vm::interp::Limits {
        fuel: Some(2_000_000),
        heap_limit_bytes: Some(8 * 1024 * 1024),
    };
    let mut vm = common::boot_program(program, limits, None);
    vm.call::<_, i64>(offer, ()).expect("run")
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
export function marker() -> int64 {
    return 1;
}
"#;

const APP_PAIR: &str = r#"
import { Pair } from "pairz";
export struct AppMark { public n: int64 }
offer function main() -> int64 {
    let p = Pair::<int64, string> { fst: 40, snd: "x" };
    return p.first() + 2;
}
"#;

#[test]
fn the_owner_compiles_once() {
    const PASSIVE: &str = r#"
import { Pair } from "pairz";
export struct AppMark { public n: int64 }
offer function main() -> int64 {
    return 3;
}
"#;
    assert_eq!(
        run_world("app", PASSIVE, &[("pairz", PAIR_MARKER, &[])], "main"),
        3
    );
    assert_eq!(
        run_world("app", APP_PAIR, &[("pairz", PAIR_MARKER, &[])], "main"),
        42
    );
}

#[test]
fn an_instantiated_body_is_emitted_beside_its_owner() {
    assert_eq!(
        run_world("app", APP_PAIR, &[("pairz", PAIR_MARKER, &[])], "main"),
        42
    );
}

#[test]
fn a_body_emitted_for_a_consumer_may_ask_for_another() {
    const ECHO: &str = r#"
export function echo<T>(x: T) -> T {
    return x;
}
export function echo_marker() -> int64 {
    return 2;
}
"#;
    const WRAP: &str = r#"
import { echo } from "echo";
export struct Wrap<T> {
    public v: T;
    public function unwrapped(self) -> T {
        return echo::<T>(self.v);
    }
}
export function wrap_marker() -> int64 {
    return 1;
}
"#;
    const APP: &str = r#"
import { Wrap } from "wrap";
offer function main() -> int64 {
    let w = Wrap::<int64> { v: 40 };
    return w.unwrapped() + 2;
}
"#;
    assert_eq!(
        run_world(
            "app",
            APP,
            &[("wrap", WRAP, &["echo"]), ("echo", ECHO, &[])],
            "main"
        ),
        42
    );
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
export struct AppMark { public n: int64 }
offer function main() -> int64 {
    let a = Left::<int64> { v: 20 };
    let b = Right::<int64> { v: 22 };
    return a.left() + b.right();
}
"#;
    assert_eq!(
        run_world(
            "app",
            APP,
            &[("left", LEFT, &[]), ("right", RIGHT, &[])],
            "main"
        ),
        42
    );
}

#[test]
fn a_generic_cycle_is_refused_by_name() {
    const REC: &str = r#"
export struct Rec<T> {
    public v: T;
    public function go(self) -> int64 {
        let r = Rec::<Rec<T>> { v: self };
        return r.go();
    }
}
"#;
    const APP: &str = r#"
import { Rec } from "recz";
offer function main() -> int64 {
    let r = Rec::<int64> { v: 1 };
    return r.go();
}
"#;
    let (program, _) = world_program("app", APP, &[("recz", REC, &[])]);
    let compiled = rut_driver::Session::builder()
        .bundle(program)
        .build()
        .compile()
        .expect("composes");
    assert!(
        compiled.diags().len() == 1,
        "exactly one diagnostic: {:?}",
        compiled.diags()
    );
    let msg = &compiled.diags()[0].message;
    assert!(
        msg.contains("cycle") && msg.contains("go"),
        "the diagnostic names the declaration that closes the cycle: {msg}"
    );
}

#[test]
fn a_type_met_in_declare_is_asked_for() {
    const APP: &str = r#"
import { Pair } from "pairz";
export struct Holder { public p: Pair<int64, string> }
offer function main() -> int64 {
    let h = Holder { p: Pair::<int64, string> { fst: 40, snd: "x" } };
    return h.p.first() + 2;
}
"#;
    assert_eq!(run_world("app", APP, &[("pairz", PAIR, &[])], "main"), 42);
}

#[test]
fn consumer_and_owner_name_one_row() {
    const APP1: &str = r#"
import { Pair } from "pairz";
export struct App1Mark { public n: int64 }
export function from_app1() -> int64 {
    let p = Pair::<int64, string> { fst: 40, snd: "x" };
    return p.first();
}
"#;
    const APP2: &str = r#"
import { Pair } from "pairz";
import { from_app1 } from "app1";
export struct App2Mark { public n: int64 }
offer function main() -> int64 {
    let p = Pair::<int64, string> { fst: 0, snd: "y" };
    return p.first() + from_app1() + 2;
}
"#;
    assert_eq!(
        run_world(
            "app2",
            APP2,
            &[("app1", APP1, &["pairz"]), ("pairz", PAIR, &[])],
            "main"
        ),
        42
    );
}

#[test]
fn the_owner_s_own_row_is_the_instantiation_s() {
    const OWNER: &str = r#"
export struct Pair<A, B> {
    public fst: A;
    public snd: B;
}
export function make() -> Pair<int64, string> {
    return Pair::<int64, string> { fst: 40, snd: "x" };
}
export function marker() -> int64 { return 1; }
"#;
    const APP: &str = r#"
import { make } from "pairz";
export struct AppMark { public n: int64 }
offer function main() -> int64 {
    let p = make();
    return p.fst + 2;
}
"#;
    assert_eq!(run_world("app", APP, &[("pairz", OWNER, &[])], "main"), 42);
}
