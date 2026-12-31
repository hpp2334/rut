//! Statement/region temporary lifetimes: every owned non-persistent
//! reference temporary dies at the end of the evaluation region that
//! produced it — a statement body, an `if`/`while`/`for-c` condition or
//! update, a `when` scrutinee, a block tail, or a return expression —
//! and early `break`/`continue`/`return` drop the active regions before
//! branching. Persistent binding cells, params, captures, and async state
//! slots stay outside the region drops.

mod common;
use common as rut_vm;
use std::cell::RefCell;
use std::rc::Rc;

fn compiled(spec: &str, src: &str) -> common::GraphOutput {
    graph_of(
        rut_driver::Session::builder()
            .bundle(rut_driver::BundleBuilder::module(spec, src).build())
            .build()
            .compile(),
    )
}

fn graph_of(c: Result<rut_driver::CompiledRun, rut_driver::RunError>) -> common::GraphOutput {
    match c {
        Ok(c) => common::GraphOutput::from_compiled(c.clone()),
        Err(e) => common::GraphOutput {
            diags: vec![common::test_diag(e.msg)],
            program: None,
        },
    }
}

/// Compile, verify, and run `main` — the i32 checksum (0 = pass).
fn run_main(src: &str) -> i32 {
    let out = compiled("app_main", src);
    assert!(
        out.diags.is_empty(),
        "{}",
        out.diags
            .iter()
            .map(|d| d.msg.clone())
            .collect::<Vec<_>>()
            .join("\n")
    );
    let progs = out.program.expect("linked program");
    let limits = rut_vm::interp::Limits {
        fuel: Some(5_000_000),
        heap_limit_bytes: Some(16 * 1024 * 1024),
    };
    rut_vm::interp::Vm::builder()
        .program(Rc::new(progs))
        .limits(limits)
        .hosts(rut_vm::interp::HostRegistry::new())
        .build()
        .expect("vm")
        .call::<_, i32>("main", ())
        .expect("run")
}

/// The logged lane (ink Logger): capture disposal-hook lines.
fn run_logged(src: &str) -> (Vec<String>, Option<String>) {
    let combined = format!("{src}\nimport {{ Logger }} from \"ink\";\n");
    let world: Vec<rut_driver::Pkg> = common::zip_pkgs("ink");
    let program = world
        .iter()
        .cloned()
        .fold(rut_driver::Bundle::builder().root("app_main"), |b, p| {
            b.pkg(p)
        })
        .pkg(
            rut_driver::Pkg::builder("app_main", &combined)
                .manifest(rut_driver::Manifest::lib("app_main", &["ink"]))
                .build(),
        )
        .build();
    let lines: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
    let limits = rut_vm::interp::Limits {
        fuel: Some(5_000_000),
        heap_limit_bytes: Some(16 * 1024 * 1024),
    };
    let mut vm = common::boot_program(program, limits, Some(lines.clone()));
    let trap = match vm.call::<_, i32>("main", ()) {
        Ok(_) => None,
        Err(t) => Some(t.name()),
    };
    let out_lines = lines.borrow().clone();
    (out_lines, trap)
}

const TILE: &str = r#"
struct Tile {
    public n: i32;
    function new(n: i32) -> Self { return Self { n: n }; }
}
"#;

// ---- optional comparisons release their operands -------------------------

#[test]
fn optional_ne_nil_and_eq_nil_release_operands() {
    let src = format!(
        r#"{TILE}
import {{ Weak }} from "builtin";
offer function main() -> i32 {{
    let t = Tile::new(1);
    let w = Weak::new(t);
    let o: ?Tile = t;
    t = Tile::new(2);
    let present = (o != nil);
    if (!present) {{ return 1; }}
    o = nil;
    if (w.upgrade() != nil) {{ return 2; }}

    let t4 = Tile::new(4);
    let w4 = Weak::new(t4);
    let o4: ?Tile = t4;
    t4 = Tile::new(5);
    let absent = (o4 == nil);
    if (absent) {{ return 3; }}
    o4 = nil;
    if (w4.upgrade() != nil) {{ return 4; }}

    let n: ?Tile = nil;
    if (!(n == nil)) {{ return 5; }}
    return 0;
}}
"#
    );
    assert_eq!(run_main(&src), 0);
}

#[test]
fn optional_eq_optional_releases_both_operands() {
    let src = format!(
        r#"{TILE}
import {{ Weak }} from "builtin";
offer function main() -> i32 {{
    let a = Tile::new(1);
    let wa = Weak::new(a);
    let b = Tile::new(2);
    let wb = Weak::new(b);
    let oa: ?Tile = a;
    let ob: ?Tile = b;
    a = Tile::new(3);
    b = Tile::new(4);
    let same = (oa == ob);
    if (same) {{ return 1; }}
    oa = nil;
    if (wa.upgrade() != nil) {{ return 2; }}
    ob = nil;
    if (wb.upgrade() != nil) {{ return 3; }}

    let c = Tile::new(5);
    let wc = Weak::new(c);
    let oc: ?Tile = c;
    c = Tile::new(6);
    let oc2 = oc;
    if (!(oc == oc2)) {{ return 4; }}
    oc = nil;
    oc2 = nil;
    if (wc.upgrade() != nil) {{ return 5; }}
    return 0;
}}
"#
    );
    assert_eq!(run_main(&src), 0);
}

#[test]
fn if_guard_releases_operand_before_body() {
    let src = format!(
        r#"{TILE}
import {{ Weak }} from "builtin";
offer function main() -> i32 {{
    let t = Tile::new(1);
    let w = Weak::new(t);
    let o: ?Tile = t;
    t = Tile::new(2);
    if (o != nil) {{
        o = nil;
        if (w.upgrade() != nil) {{ return 1; }}
    }} else {{
        return 2;
    }}
    return 0;
}}
"#
    );
    assert_eq!(run_main(&src), 0);
}

// ---- postfix assert and receivers ----------------------------------------

#[test]
fn assert_and_field_receivers_release_referents() {
    let src = format!(
        r#"{TILE}
import {{ Weak }} from "builtin";
offer function main() -> i32 {{
    // o! operand temp dies at the statement end
    let r = Tile::new(11);
    let w = Weak::new(r);
    let o: ?Tile = r;
    r = Tile::new(12);
    let t: Tile = o!;
    if (t.n != 11) {{ return 1; }}
    o = nil;
    t = Tile::new(13);
    if (w.upgrade() != nil) {{ return 2; }}

    // o!.v: both the asserted receiver and the field receiver die
    let r2 = Tile::new(21);
    let w2 = Weak::new(r2);
    let o2: ?Tile = r2;
    r2 = Tile::new(22);
    let x = o2!.n;
    if (x != 21) {{ return 3; }}
    o2 = nil;
    if (w2.upgrade() != nil) {{ return 4; }}

    // plain field receiver temp dies with its statement
    let b = Tile::new(31);
    let w3 = Weak::new(b);
    let y = b.n;
    if (y != 31) {{ return 5; }}
    b = Tile::new(32);
    if (w3.upgrade() != nil) {{ return 6; }}
    return 0;
}}
"#
    );
    assert_eq!(run_main(&src), 0);
}

// ---- array temporaries ----------------------------------------------------

#[test]
fn array_pop_discard_releases_popped_element() {
    let src = format!(
        r#"{TILE}
import {{ Weak }} from "builtin";
function stash(arr: [Tile]) -> Weak<Tile> {{
    let r = Tile::new(7);
    arr.push(r);
    return Weak::new(r);
}}
offer function main() -> i32 {{
    let arr: [Tile] = [];
    let w = stash(arr);
    arr.pop();
    if (w.upgrade() != nil) {{ return 1; }}
    return 0;
}}
"#
    );
    assert_eq!(run_main(&src), 0);
}

#[test]
fn array_push_and_literal_release_operand_temps() {
    let src = format!(
        r#"{TILE}
import {{ Weak }} from "builtin";
offer function main() -> i32 {{
    let arr: [Tile] = [];
    let r = Tile::new(1);
    let w = Weak::new(r);
    arr.push(r);
    r = Tile::new(2);
    arr = [];
    if (w.upgrade() != nil) {{ return 1; }}

    let r2 = Tile::new(3);
    let w2 = Weak::new(r2);
    let arr2 = [r2];
    r2 = Tile::new(4);
    arr2 = [];
    if (w2.upgrade() != nil) {{ return 2; }}
    return 0;
}}
"#
    );
    assert_eq!(run_main(&src), 0);
}

#[test]
fn loop_iterations_release_their_temps() {
    let src = format!(
        r#"{TILE}
import {{ Weak }} from "builtin";
offer function main() -> i32 {{
    let i = 0;
    while (i < 3) {{
        let t = Tile::new(i + 10);
        let w = Weak::new(t);
        let o: ?Tile = t;
        t = Tile::new(100);
        let present = (o != nil);
        if (!present) {{ return 1; }}
        o = nil;
        if (w.upgrade() != nil) {{ return 2; }}
        i += 1;
    }}
    return 0;
}}
"#
    );
    assert_eq!(run_main(&src), 0);
}

// ---- control flow ---------------------------------------------------------

#[test]
fn control_flow_conditions_and_returns_release_temps() {
    let src = format!(
        r#"{TILE}
import {{ Weak }} from "builtin";
function has_it(o: ?Tile) -> bool {{
    return (o != nil);
}}
function pick(flag: bool, o: ?Tile) -> Tile {{
    if (flag) {{
        return o!;
    }}
    return Tile::new(99);
}}
offer function main() -> i32 {{
    let t = Tile::new(1);
    let w = Weak::new(t);
    let o: ?Tile = t;
    t = Tile::new(2);
    if (!has_it(o)) {{ return 1; }}

    // while condition: the comparison temp is dead before the body
    let loops = 0;
    while (o != nil) {{
        o = nil;
        if (w.upgrade() != nil) {{ return 2; }}
        loops += 1;
    }}
    if (loops != 1) {{ return 3; }}

    // for-c condition/update: condition temp dies before body
    let tc = Tile::new(10);
    let wc = Weak::new(tc);
    let oc: ?Tile = tc;
    tc = Tile::new(11);
    let iters = 0;
    for (let i = 0; i < 3 && oc != nil; i += 1) {{
        oc = nil;
        if (wc.upgrade() != nil) {{ return 4; }}
        iters += 1;
    }}
    if (iters != 1) {{ return 5; }}

    // early return moves an owned value out without zeroing it
    let picked = Tile::new(20);
    let wp = Weak::new(picked);
    let op: ?Tile = picked;
    picked = Tile::new(21);
    let out = pick(true, op);
    if (out.n != 20) {{ return 6; }}
    op = nil;
    out = Tile::new(22);
    if (wp.upgrade() != nil) {{ return 7; }}
    return 0;
}}
"#
    );
    assert_eq!(run_main(&src), 0);
}

#[test]
fn for_header_expressions_release_internal_temps() {
    let src = r#"
import { Weak } from "builtin";
struct Tile {
    public n: i32;
    function new(n: i32) -> Self { return Self { n: n }; }
}
struct Holder {
    public arr: [i32];
    public m: map<str, i32>;
    function new() -> Self {
        return Self { arr: [1, 2, 3], m: map::<str, i32>{ "a": 1, "b": 2 } };
    }
}
offer function main() -> i32 {
    // for-c init: internal temps die before the first iteration
    let t = Tile::new(1);
    let wt = Weak::new(t);
    let ot: ?Tile = t;
    t = Tile::new(2);
    let ran = 0;
    for (let i = ot!.n; i < 2; i += 1) {
        ot = nil;
        if (wt.upgrade() != nil) { return 1; }
        ran += 1;
    }
    if (ran != 1) { return 2; }

    // for-of iterable: internal temps die before iteration begins
    let h = Holder::new();
    let wh = Weak::new(h);
    let oh: ?Holder = h;
    h = Holder::new();
    let seen = 0;
    for (let x of oh!.arr) {
        if (seen == 0) {
            oh = nil;
            if (wh.upgrade() != nil) { return 3; }
        }
        seen += x;
    }
    if (seen != 6) { return 4; }

    // map for-of iterable: same header release
    let hm = Holder::new();
    let whm = Weak::new(hm);
    let ohm: ?Holder = hm;
    hm = Holder::new();
    let entries = 0;
    for (const (k, v) of ohm!.m) {
        if (entries == 0) {
            ohm = nil;
            if (whm.upgrade() != nil) { return 5; }
        }
        entries += 1;
    }
    if (entries != 2) { return 6; }
    return 0;
}
"#;
    assert_eq!(run_main(src), 0);
}

#[test]
fn break_and_continue_drop_temps_and_preserve_loop_values() {
    let src = format!(
        r#"{TILE}
import {{ Weak }} from "builtin";
offer function main() -> i32 {{
    let arr: [Tile] = [Tile::new(1), Tile::new(2), Tile::new(3), Tile::new(4)];
    let sum = 0;
    for (let x of arr) {{
        if (x.n == 2) {{ continue; }}
        if (x.n == 4) {{ break; }}
        sum += x.n;
    }}
    if (sum != 4) {{ return 1; }}

    let r = Tile::new(9);
    let w = Weak::new(r);
    let o: ?Tile = r;
    r = Tile::new(10);
    let tail = 0;
    for (let i = 0; i < 2; i += 1) {{
        if (i == 0) {{
            let present = (o != nil);
            if (!present) {{ return 2; }}
            o = nil;
            if (w.upgrade() != nil) {{ return 3; }}
            continue;
        }}
        tail = 1;
    }}
    if (tail != 1) {{ return 4; }}
    return 0;
}}
"#
    );
    assert_eq!(run_main(&src), 0);
}

#[test]
fn when_scrutinee_releases_its_temps_before_the_arms() {
    let src = format!(
        r#"{TILE}
import {{ Weak }} from "builtin";
offer function main() -> i32 {{
    let t = Tile::new(1);
    let w = Weak::new(t);
    let o: ?Tile = t;
    t = Tile::new(2);
    let res = when (o != nil) {{
        true -> {{
            o = nil;
            if (w.upgrade() != nil) {{ return 1; }}
            1
        }},
        false -> 0,
    }};
    if (res != 1) {{ return 2; }}
    return 0;
}}
"#
    );
    assert_eq!(run_main(&src), 0);
}

// ---- disposal count and timing -------------------------------------------

#[test]
fn disposal_runs_once_at_the_drain_after_early_death() {
    let src = r#"
import { DisposalContext, Weak } from "builtin";
struct R {
    public n: i32 = 0;
    [disposal] function release(self, cx: DisposalContext) {
        let n2 = self.n; Logger::new("t").info(f"gone {n2}");
    }
}
offer function main() -> i32 {
    let log = Logger::new("t");
    let r = R { n: 1 };
    let w = Weak::new(r);
    let o: ?R = r;
    r = R { n: 2 };
    let present = (o != nil);
    if (!present) { return 1; }
    o = nil;
    if (w.upgrade() != nil) { return 2; }
    log.info("still in main");
    r = R { n: 3 };
    return 0;
}
"#;
    let (lines, trap) = run_logged(src);
    assert_eq!(trap, None, "no trap");
    assert_eq!(lines.first().map(String::as_str), Some("still in main"));
    assert_eq!(lines.len(), 4, "exactly three disposals once: {lines:?}");
    for n in 1..=3 {
        assert_eq!(
            lines.iter().filter(|l| *l == &format!("gone {n}")).count(),
            1,
            "gone {n} logged once: {lines:?}"
        );
    }
    assert_eq!(lines[1..].len(), 3);
    assert!(
        lines[1..].iter().all(|l| l.starts_with("gone ")),
        "all disposals drain after main's log: {lines:?}"
    );
}
