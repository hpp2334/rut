//! VM-verified equivalence — the user's third ruling: reformatting must
//! never change program behavior. Each probe runs the FULL pipeline
//! (compile → link → `Vm::call`) on the original and on its formatted
//! text; both must log IDENTICAL lines through `ink`. This is the
//! honest compensation for the AST's absent paren nodes: only the VM
//! can prove the re-paren table preserved meaning.

use rut_host::{HostEngine, Limits, ProviderPolicy};

/// compile + run `main`, returning the printed lines in order
fn run(src: &str) -> Result<Vec<String>, String> {
    let fixture = rut_testkit::fixture_package("print");
    let mut program = rut_driver::Bundle::builder();
    for p in fixture.pkgs() {
        program = program.pkg(p.clone());
    }
    program = program.pkg(
        rut_driver::Pkg::builder("probe", src)
            .manifest(rut_driver::Manifest::lib("probe", &["print"]))
            .build(),
    );
    let program = program.root("probe").build();
    let compiled = rut_driver::Session::builder()
        .bundle(program)
        .build()
        .compile()
        .map_err(|e| format!("compile: {e}"))?;
    if !compiled.diags().is_empty() {
        return Err(format!("compile: {}", compiled.render_diags()));
    }
    let limits = Limits {
        fuel: 200_000_000,
        cancel_fuel: 1_000_000,
        heap_limit_bytes: Some(64 << 20),
    };
    let mut engine =
        rut_wasmtime::Engine::builder(compiled.into_engine_input().map_err(|e| e.message)?)
            .provider_policy(ProviderPolicy::new())
            .limits(limits)
            .build()
            .map_err(|t| format!("boot: {}", t.message))?;
    engine
        .call_offer::<_, ()>("main", ())
        .map_err(|t| format!("run: {}", t.message))?;
    let _ = engine.drive(rut_host::Wait::Block);
    Ok(engine.take_output_lines())
}

fn probe(name: &str, src: &str) {
    let want = run(src).unwrap_or_else(|e| panic!("{name}: original does not run: {e}"));
    assert!(!want.is_empty(), "{name}: the probe logged nothing");
    let fmted = rut_fmt::format(src, &rut_fmt::Style::default())
        .unwrap_or_else(|ds| panic!("{name}: fmt refused: {}", ds[0].message));
    let got = run(&fmted).unwrap_or_else(|e| panic!("{name}: FORMATTED text does not run: {e}"));
    assert_eq!(want, got, "{name}: the VM output changed under formatting");
    // idempotence rides along (cheap here, asserted corpus-wide elsewhere)
    let again = rut_fmt::format(&fmted, &rut_fmt::Style::default())
        .unwrap_or_else(|ds| panic!("{name}: fmt(fmt) refused: {}", ds[0].message));
    assert_eq!(fmted, again, "{name}: fmt(fmt(x)) != fmt(x)");
}

#[test]
fn precedence_matrix_survives_formatting() {
    probe(
        "precedence",
        r#"
import { print } from "print";
offer function main() {
    let a = 1 + 2 * 3 - 4 / 2;          // 5
    let b = (1 + 2) * (3 - 4) / 2;      // -1.5 → int -1
    let c = 1 - 2 - 3;                  // left-assoc: -4
    let d = 1 - (2 - 3);                // parens: 2
    let e = 2 << 3 + 1;                 // shifts bind looser: 32
    let f = 10 & 6 | 12 ^ 4;            // bit ladder
    let g = 1 < 2 == true;              // comparison level
    let h = 3 % 2 * 4;                  // 4
    print(f"{a} {b} {c} {d} {e} {f} {g} {h}");
}
"#,
    );
}

#[test]
fn unary_chains_and_as_survive_formatting() {
    probe(
        "unary-as",
        r#"
import { print } from "print";
offer function main() {
    let x = 7;
    let a = -x + -(-x);                 // -7 + 7 = 0
    let b = !(a == 0);                  // false
    let d = 300 as uint8;                   // 44 (truncate)
    let e = (1 + 2) as int64 * 2;          // 6 — the cast's operand is a GROUP
    let f = -(d as int32);                 // unary over a cast group: -44
    print(f"{a} {b} {d} {e} {f}");
}
"#,
    );
}

#[test]
fn bool_ladder_and_type_question_survive_formatting() {
    probe(
        "boolean-type-question",
        r#"
import { is_same_type } from "builtin";
import { print } from "print";
struct Box {
    v: int32;
}
offer function main() {
    let bx = Box { v: 9 };
    let t = is_same_type::<Box, Box>();    // the identity compare
    let y = true && false || true;       // && over ||
    let z = 1 == 2 || 3 >= 3 && 4 > 3;   // mixed ladder
    print(f"{t} {y} {z}");
}
"#,
    );
}

#[test]
fn when_arms_trailing_commas_and_else_survive_formatting() {
    probe(
        "when",
        r#"
import { print } from "print";
offer function main() {
    let describe = function (n: int32) -> string {
        return when (n) {
            0 -> "zero",
            1, 2, 3 -> "small",
            else -> "big",
        };
    };
    print(describe(0));
    print(describe(2));
    print(describe(9));
}
"#,
    );
}

#[test]
fn fstring_interpolations_and_escapes_survive_formatting() {
    probe(
        "fstring",
        r#"
import { print } from "print";
offer function main() {
    let name = "fmt";
    let n = 42;
    let v = n + 8; print(f"hi {name} n={n} sum={v} braced={{literal}} tab\tend");
}
"#,
    );
}

#[test]
fn empty_containers_and_struct_literals_survive_formatting() {
    probe(
        "containers",
        r#"
import { print } from "print";
struct P {
    x: int32;
    y: int32;
}
offer function main() {
    let empty: [int32] = [];
    let xs = [1, 2, 3];
    let rep = [0; 3];
    let p = P { x: 1, y: 2 };
    let v = empty.length(); let v2 = xs.length(); let v3 = rep[1]; let v4 = p.x + p.y; print(f"{v} {v2} {v3} {v4}");
}
"#,
    );
}

#[test]
fn struct_field_init_shorthand_survives_formatting() {
    // `Task { id, .. }` — the field-init shorthand. The record entry
    // records its `colon` flag (`false` for the shorthand), so fmt keeps
    // the written shorthand: round-trip, idempotence, and identical VM
    // output.
    let src = r#"
import { print } from "print";
struct Task {
    id: int32;
    title: string;
    completed: boolean;
}
offer function main() {
    let id = 7;
    let t = Task { id, title: "Eat an apple", completed: false };
    let id2 = t.id; let title2 = t.title; let completed2 = t.completed; print(f"{id2} {title2} {completed2}");
}
"#;
    let want = run(src).unwrap_or_else(|e| panic!("shorthand: original does not run: {e}"));
    assert_eq!(want, vec!["7 Eat an apple false"]);
    let fmted = rut_fmt::format(src, &rut_fmt::Style::default())
        .unwrap_or_else(|ds| panic!("shorthand: fmt refused: {}", ds[0].message));
    assert!(
        fmted.contains("Task { id, title:"),
        "the shorthand stays a shorthand: {fmted}"
    );
    let got = run(&fmted).unwrap_or_else(|e| panic!("shorthand: FORMATTED text does not run: {e}"));
    assert_eq!(
        want, got,
        "shorthand: the VM output changed under formatting"
    );
    let again = rut_fmt::format(&fmted, &rut_fmt::Style::default())
        .unwrap_or_else(|ds| panic!("shorthand: fmt(fmt) refused: {}", ds[0].message));
    assert_eq!(fmted, again, "shorthand: fmt(fmt(x)) != fmt(x)");
}

#[test]
fn comments_around_everything_survive_formatting() {
    probe(
        "comments",
        r#"
// leading file comment
import { print } from "print";

function zero_or_other(x: int32) -> int32 {
    when (x) {
        0 -> { // [zero open]
            // [zero body]
        }, // [zero close]
        else -> { let z = 1; },
    }
    return 0;
}

// a function with comments EVERYWHERE
offer function main() {
    // before a statement
    /* a block comment
       spanning lines */
    let x = 1 + // inside an expression
        2;
    let y = zero_or_other(1);
    // before the log
    print(f"{x} {y}"); // the tail
}
// the file tail
"#,
    );
}

#[test]
fn index_field_calls_survive_formatting() {
    probe(
        "postfix",
        r#"
import { print } from "print";
export function pick(xs: [int32], i: int32) -> (int32, boolean) {
    if (i >= 0 && i < xs.length()) {
        return (xs[i], true);
    }
    return (0, false);
}
offer function main() {
    let xs: [int32] = [10, 20, 30];
    let a = xs[1] + xs.length();            // index + method
    let pair = pick(xs, 2);              // the (T, ok) record
    if (pair.1) {
        let v = pair.0; print(f"{a} {v}");
    }
}
"#,
    );
}

#[test]
fn an_async_block_tail_survives_formatting() {
    // the awaited async block's tail is the program's observable: fmt
    // used to drop the tail, and the formatted text logged `tail 0`
    // where the original logged `tail 3`. (The tail's value does not
    // ride the future's result in this build — `return`s set T — so
    // the tail is observed through the captured cell it writes.)
    probe(
        "async-tail",
        r#"
import { print } from "print";
import { launch_future } from "builtin";
struct Box {
    v: int32;
}
offer function main() {
    let b = Box { v: 0 };
    let f = async {
        let g = async {
            b.v = 1 + 2
        };
        await g;
        let v2 = b.v; print(f"tail {v2}");
    };
    launch_future(f);
}
"#,
    );
}

#[test]
fn struct_literal_in_postfix_position_survives_formatting() {
    // ground truth 1: a composite literal leaves the atom frame, so
    // `(P { a: 1 }).a` needs its group — fmt used to drop it and the
    // formatted text stopped compiling (`expected ';', found '.'`).
    // The field value is the program's observable.
    probe(
        "struct-postfix",
        r#"
import { print } from "print";
struct P {
    a: int32;
}
offer function main() {
    let x = (P { a: 1 }).a;
    print(f"{x}");
}
"#,
    );
}

#[test]
fn loop_header_const_survives_formatting() {
    // the loop-header `const` (the for-of opt-out) and a `const`
    // binding ride fmt without changing behavior — the const law makes
    // the flag semantic, so a lost or misprinted `const` would change
    // what the formatted text may reassign, which the VM run below
    // would catch (the const header's write-through must still run).
    // The byte-level round-trip + idempotence pins live in pin.rs
    // (`loop_header_const_survives_parse_fmt_parse`); the field-write
    // target prints bare (`t.done = ..` — the same `Assign` as the
    // paren spelling, so the group drops) and must re-parse to the
    // same program.
    probe(
        "loop-const",
        r#"
import { print } from "print";
struct Task {
    done: boolean;
}
offer function main() {
    const tasks = [Task { done: false }, Task { done: true }];
    for (const t of tasks) {
        t.done = !t.done;
    }
    let total = 0;
    for (let i = 0; i < 4; i += 1) {
        total += i;
    }
    let first = tasks[0].done;
    let second = tasks[1].done;
    print(f"{first} {second} {total}");
}
"#,
    );
}

#[test]
fn when_bound_temporary_survives_formatting() {
    // ground truth 2: a bound `when` temporary cited in an f-string
    // interpolation runs and formats identically. The when's VALUE rides
    // the log line — the program's observable.
    probe(
        "when-bound",
        r#"
import { print } from "print";
offer function main() {
    let n = 2;
    let v = when (n) { 1 -> 10, else -> 20 }; let msg = f"n={v}";
    print(msg);
}
"#,
    );
}

#[test]
fn impl_head_survives_formatting() {
    // the declared-conformance head clause is a naming position: the
    // formatter reprints it between the head and the body, and the
    // formatted text still compiles and runs to the same observable.
    probe(
        "impl-head",
        r#"
import { print } from "print";
interface Shape {
    function area(self) -> float64;
}
struct Point implement Shape {
    x: float64;
    y: float64;
    public function area(self) -> float64 { return self.x * self.y; }
}
offer function main() {
    let p = Point { x: 2.0, y: 3.0 };
    let v = p.area(); print(f"{v}");
}
"#,
    );
}
