//! flow e2e — the `rut/flow` push-pipeline package through the shipped
//! source-zip lane: the consumer world mounts the unpacked `dist/std`
//! flow zip (the exact bytes jsDelivr serves at the pinned tag — its
//! closure rides inside), and every case runs the full pipeline:
//! compile → decode → verify → interpret. The surface: the `Flow::new`
//! push-fn entries (the wrapper constructions are flow's own — the
//! wrappers stay the declared `IntoFlow` rows), the adapters
//! (`map`/`filter`/`take`/`skip`/`count`/`fold`/`enumerate`/`for_each`),
//! the `ArrFlow::from_flow` + `collected()` sink, chains consumed
//! through the member drive (`iterate`/`for_each` — v31: `for..of`
//! takes a sequence only, so a pipeline drives through its members),
//! the identity row, and
//! stop-propagation through `take`. A set is `map<T, nil>` — there is
//! no set wrapper.
//!
//! The spellings below are the surface under test.

use rut_vm::interp::{HostRegistry, Limits, Vm};
use std::path::PathBuf;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The flow closure's unpacked zip — the exact bytes jsDelivr serves
/// at the pinned tag: the zip carries its closure closed (the
/// rewritten rows resolve inside), so ONE unpack mounts the whole
/// graph — no container dep rides inside it (`map` and `[T]` are
/// primitives). This is the
/// source transport's own lane (`rut install` unpacks the same bytes
/// into `deps/<name>@<fp16>/` and mounts the directory package it
/// carries).
fn unpacked_flow() -> Vec<rut_driver::Pkg> {
    let base = root();
    let bytes = std::fs::read(base.join("dist/std/flow.zip"))
        .unwrap_or_else(|e| panic!("dist/std/flow.zip: {e}"));
    let entries =
        rut_driver::bundle::read_srczip(&bytes).unwrap_or_else(|e| panic!("read flow.zip: {e}"));
    let dir = rut_testkit::Scratch::new("flow-e2e");
    for (path, data) in &entries {
        let p = dir.join(path);
        if let Some(parent) = p.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(&p, data).unwrap();
    }
    let program =
        rut_native::dir_pkgs(&dir).unwrap_or_else(|e| panic!("mount flow (unpacked zip): {e}"));
    program.pkgs().to_vec()
}

/// The consumer world: core + calc mounted, the flow closure's
/// unpacked zip, ink for the logger.
fn setup(src: &str) -> (Vm, std::rc::Rc<std::cell::RefCell<Vec<String>>>) {
    let base = root();
    let mut program = rut_driver::Bundle::builder();
    let ink = rut_native::dir_pkgs(&base.join("rut/ink")).expect("mount ink");
    for p in ink.pkgs() {
        program = program.pkg(p.clone());
    }
    for p in unpacked_flow() {
        program = program.pkg(p);
    }
    program =
        program.pkg(rut_native::tree_pkg("calc_host").expect("the toolchain tree's rut/calc_host"));
    // the root DECLARES its uses structurally — exactly the heads this
    // world mounts (calc, ink, flow; the bundles ride their own
    // committed manifests)
    program = program.pkg(
        rut_driver::Pkg::builder("app", src, rut_driver::Mode::Impl)
            .manifest(rut_driver::Manifest::lib("app", &["calc", "flow", "ink"]))
            .build(),
    );
    let program = program.build();
    let ctx = program.host_pkg_ctx();
    let compiled = rut_driver::Session::builder()
        .bundle(program)
        .entrypoint("app")
        .build()
        .compile()
        .unwrap();
    assert!(
        compiled.graph.diags.is_empty(),
        "diags:\n{}",
        compiled
            .graph
            .diags
            .iter()
            .map(|d| d.msg.clone())
            .collect::<Vec<_>>()
            .join("\n")
    );
    let prog = compiled.graph.program.expect("linked program");
    let flat = rut_core::link::flatten(prog);
    rut_vm::verify::verify(&flat).expect("verify");
    let lines = std::rc::Rc::new(std::cell::RefCell::new(Vec::<String>::new()));
    let sink = lines.clone();
    let mut hosts = HostRegistry::new();
    hosts.install_host_pkg(
        &ctx,
        rut_std::logger::pkg(move |m| sink.borrow_mut().push(m.to_string())),
    );
    hosts.install_host_pkg(&ctx, rut_std::math::pkg());
    hosts.verify_against(&ctx.flatten());
    let limits = Limits {
        fuel: Some(8_000_000),
        heap_limit_bytes: Some(16 * 1024 * 1024),
        interrupt_every: 1024,
    };
    let vm = Vm::builder()
        .program(std::rc::Rc::new(flat))
        .limits(limits)
        .hosts(hosts)
        .build()
        .expect("vm");
    (vm, lines)
}

fn run(src: &str) -> Vec<String> {
    let (mut vm, lines) = setup(src);
    vm.call::<_, ()>("main", ()).expect("main");
    let out = lines.borrow().clone();
    out
}

#[test]
fn array_pipeline_map_filter_take_into_array_sink() {
    // the README surface: spelled entry, adapters, the array sink
    // (adapted at landing: `count`/`for_each` are Flow's one-drive
    // consumers, not the array's — the drain reads the wrapper's field)
    let lines = run(r#"
use flow::{ ArrFlow, Flow, IntoFlow, FromFlow };
use ink::{ Logger };

fn src<T>(xs: [T]) -> Flow<T> {
    return Flow::new(fn (emit: fn(T) -> bool) -> nil {
        for (let x of xs) { if (!emit(x)) { return; } }
    });
}

entry fn main() -> nil {
    let log = Logger::new("flow");
    let nums: [i32] = [];
    nums.push(1); nums.push(2); nums.push(3); nums.push(4); nums.push(5); nums.push(6);
    let picked: [i32] = ArrFlow<i32>::from_flow(src(nums)
        .map(fn(x: i32) -> i32 { return x * 2; })
        .filter(fn(x: i32) -> bool { return x > 3; })
        .take(4)).collected();
    log.info(f"picked={picked.len()} first={picked[0]} last={picked[picked.len()-1]}");
}
"#);
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(lines[0].contains("picked=4"), "{lines:?}");
    assert!(lines[0].contains("first=4"), "{lines:?}");
    assert!(lines[0].contains("last=10"), "{lines:?}");
}

#[test]
fn adapters_take_skip_count_and_chain_member_drive() {
    // take/skip/count over an array source; a chain feeding the member
    // drive (v31: `for..of` takes a sequence only — a Flow is driven
    // through its `iterate` member, `return false` playing `break`)
    let lines = run(r#"
use flow::{ ArrFlow, Flow, IntoFlow, FromFlow };
use ink::{ Logger };

fn src<T>(xs: [T]) -> Flow<T> {
    return Flow::new(fn (emit: fn(T) -> bool) -> nil {
        for (let x of xs) { if (!emit(x)) { return; } }
    });
}

entry fn main() -> nil {
    let log = Logger::new("flow");
    let nums: [i32] = [];
    let i = 0;
    while (i < 10) { nums.push(i); i += 1; }
    let page: [i32] = ArrFlow<i32>::from_flow(src(nums).skip(2).take(3)).collected();
    log.info(f"page n={page.len()} first={page[0]} last={page[page.len()-1]}");
    let total: i32 = src(nums).filter(fn(x: i32) -> bool { return x % 2 == 0; }).count();
    log.info(f"evens={total}");
    let grabbed: [i32] = [];
    src(nums).take(4).iterate(fn (x: i32) -> bool {
        grabbed.push(x);
        return true;
    });
    log.info(f"member n={grabbed.len()} first={grabbed[0]} last={grabbed[grabbed.len()-1]}");
}
"#);
    assert_eq!(lines.len(), 3, "{lines:?}");
    assert!(lines[0].contains("first=2"), "{lines:?}");
    assert!(lines[0].contains("last=4"), "{lines:?}");
    assert!(lines[1].contains("evens=5"), "{lines:?}");
    assert!(lines[2].contains("n=4"), "{lines:?}");
    assert!(lines[2].contains("first=0"), "{lines:?}");
    assert!(lines[2].contains("last=3"), "{lines:?}");
}

#[test]
fn builtin_sources_array_str_bytes() {
    // the structural targets carry no members (primitives and composites
    // never satisfy anything) — a Flow wraps each of them through its
    // push fn: `[T]`, `str`, and `bytes` all feed `for..of`
    let lines = run(r#"
use flow::{ Flow };
use ink::{ Logger };

entry fn main() -> nil {
    let log = Logger::new("flow");
    let a: [i32] = [7, 8, 9];
    let n1: i32 = Flow::new(fn (emit: fn(i32) -> bool) -> nil { for (let x of a) { if (!emit(x)) { return; } } }).count();
    let s: str = "abc";
    let n2: i32 = Flow::new(fn (emit: fn(str) -> bool) -> nil { for (let c of s) { if (!emit(c)) { return; } } }).count();
    let b: bytes = bytes(3);
    let n3: i32 = Flow::new(fn (emit: fn(u8) -> bool) -> nil { for (let x of b) { if (!emit(x)) { return; } } }).count();
    log.info(f"array={n1} str={n2} bytes={n3}");
}
"#);
    assert_eq!(lines, vec!["array=3 str=3 bytes=3"], "{lines:?}");
}

#[test]
fn fold_and_enumerate() {
    // fold seeds the accumulator; enumerate pairs the index
    let lines = run(r#"
use flow::{ Flow };
use ink::{ Logger };

fn src<T>(xs: [T]) -> Flow<T> {
    return Flow::new(fn (emit: fn(T) -> bool) -> nil {
        for (let x of xs) { if (!emit(x)) { return; } }
    });
}

entry fn main() -> nil {
    let log = Logger::new("flow");
    let nums: [i32] = [];
    nums.push(10); nums.push(20); nums.push(30);
    let total: i32 = src(nums).fold(0, fn(acc: i32, x: i32) -> i32 { return acc + x; });
    let idx: [str] = [];
    src(nums).enumerate().for_each(fn(p: (i32, i32)) -> nil {
        idx.push(f"{p.0}:{p.1}");
    });
    log.info(f"total={total} idx0={idx[0]} idx2={idx[2]}");
}
"#);
    assert_eq!(lines, vec!["total=60 idx0=0:10 idx2=2:30"], "{lines:?}");
}

#[test]
fn identity_row_and_user_member_drive() {
    // the identity row: a chain re-enters as a source; a user type
    // feeds the array sink through its own `into_flow` member —
    // conformance is DECLARED (the head names the interface), the sink
    // parameter takes the EXPLICIT wrapper, and the widening is
    // spelled at the call site — and drives its own iteration through
    // its ordinary `iterate` member (v31: no marker, no for-of)
    let lines = run(r#"
use flow::{ ArrFlow, Flow, IntoFlow, FromFlow };
use ink::{ Logger };

struct CountUp {
    n: i32;

    fn new(n: i32) -> Self { return Self { n: n }; }
    fn iterate(self, emit: fn(i32) -> bool) {
        let i = 1;
        while (i <= self.n) {
            if (!emit(i)) { return; }
            i += 1;
        }
    }
    // the IntoFlow member: a local type carries it in its own body —
    // the same law the generic crossing probe pins below
    pub fn into_flow(self) -> Flow<i32> {
        let n: i32 = self.n;
        return Flow::new(fn (emit: fn(i32) -> bool) -> nil {
            let i = 1;
            while (i <= n) {
                if (!emit(i)) { return; }
                i += 1;
            }
        });
    }
}

entry fn main() -> nil {
    let log = Logger::new("flow");
    let nums: [i32] = [];
    nums.push(1); nums.push(2);
    // identity: the chain re-enters as a source
    let reentered: [i32] = ArrFlow<i32>::from_flow(CountUp::new(4).into_flow().map(fn(x: i32) -> i32 { return x + 1; }).into_flow()).collected();
    log.info(f"reentered n={reentered.len()} last={reentered[reentered.len()-1]}");
    // the user source feeds the array sink through its member, spelled at the sink
    let out: [i32] = ArrFlow<i32>::from_flow(CountUp::new(4).into_flow()).collected();
    log.info(f"countup n={out.len()} last={out[out.len()-1]}");
    // and drives its own iteration through its member
    let driven: [i32] = [];
    CountUp::new(4).iterate(fn (x: i32) -> bool {
        driven.push(x);
        return true;
    });
    log.info(f"driven n={driven.len()} last={driven[driven.len()-1]}");
}
"#);
    assert_eq!(lines.len(), 3, "{lines:?}");
    assert!(lines[0].contains("last=5"), "{lines:?}");
    assert!(lines[1].contains("countup n=4"), "{lines:?}");
    assert!(lines[1].contains("last=4"), "{lines:?}");
    assert!(lines[2].contains("driven n=4"), "{lines:?}");
    assert!(lines[2].contains("last=4"), "{lines:?}");
}

#[test]
fn consumer_satisfies_flow_generic_interface_for_local_type() {
    // the generic foreign-interface crossing, std-shaped: the consumer's
    // LOCAL generic type declares `impl IntoFlow<T>` (the interface's
    // declaration crosses the flow bundle), and the pipeline drives
    // through the concrete member — `map`/`count` run on the returned
    // chain (flow's own rows answer downstream).
    let lines = run(r#"
use flow::{ ArrFlow, Flow, IntoFlow };
use ink::{ Logger };

struct Tube<T> {
    items: [T];

    fn of(items: [T]) -> Self { return Tube { items: items }; }
    pub fn into_flow(self) -> Flow<T> {
        let src: [T] = self.items;
        return Flow::new(fn (emit: fn(T) -> bool) -> nil {
            for (let x of src) {
                if (!emit(x)) { return; }
            }
        });
    }
}

entry fn main() -> nil {
    let log = Logger::new("foreign");
    let nums: [i32] = [];
    nums.push(5); nums.push(6); nums.push(7);
    let n: i32 = Tube<i32>::of(nums).into_flow().map(fn(x: i32) -> i32 { return x * 10; }).count();
    log.info(f"tube n={n}");
}
"#);
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(lines[0].contains("tube n=3"), "{lines:?}");
}

#[test]
fn array_entry_empty_and_nonempty() {
    // DECISION RECORD (the `[T]` sink is gone): the fixed-array sink's
    // only call spelling (`[i32].from_flow(..)`) needed a type-path
    // receiver form the grammar will not grow — the owner dropped that
    // surface, and the wrappers are the only sinks now. The case drives
    // the `[T]` ENTRY through the push fn: a drained empty
    // array and a full one, one drive each.
    let lines = run(r#"
use flow::{ Flow };
use ink::{ Logger };

fn src<T>(xs: [T]) -> Flow<T> {
    return Flow::new(fn (emit: fn(T) -> bool) -> nil {
        for (let x of xs) { if (!emit(x)) { return; } }
    });
}

entry fn main() -> nil {
    let log = Logger::new("flow");
    let empty: [i32] = [];
    log.info(f"empty n={empty.len()} walked={src(empty).count()}");
    let arr: [i32] = [5, 6, 7];
    let folded: i32 = src(arr).fold(0, fn(a: i32, x: i32) -> i32 { return a * 10 + x; });
    log.info(f"arr n={arr.len()} mid={arr[1]} folded={folded}");
}
"#);
    assert_eq!(
        lines,
        vec!["empty n=0 walked=0", "arr n=3 mid=6 folded=567"],
        "{lines:?}"
    );
}

#[test]
fn take_stops_the_source() {
    // stop-propagation: flow's own `take(2)` feeds the sink exactly two
    // elements — the emit's `false` stops the source mid-drive. The
    // local member rides the same law: the drive closure's `return
    // false` (the member drive's `break`) answers the emit exactly like
    // the take stage, and the counting source stops at the third drive.
    let lines = run(r#"
use flow::{ ArrFlow, Flow, IntoFlow, FromFlow };
use ink::{ Logger };

fn src<T>(xs: [T]) -> Flow<T> {
    return Flow::new(fn (emit: fn(T) -> bool) -> nil {
        for (let x of xs) { if (!emit(x)) { return; } }
    });
}

struct Counting {
    n: i32;

    fn new() -> Self { return Self { n: 0 }; }
    fn iterate(self, emit: fn(i32) -> bool) {
        let i = 1;
        while (i <= 100) {
            self.n += 1;
            if (!emit(i)) { return; }
            i += 1;
        }
    }
}

entry fn main() -> nil {
    let log = Logger::new("flow");
    let c: Counting = Counting::new();
    let stopped: [i32] = [];
    c.iterate(fn (x: i32) -> bool {
        if (stopped.len() == 2) { return false; }
        stopped.push(x);
        return true;
    });
    log.info(f"stopped n={stopped.len()} last={stopped[1]} driven={c.n}");
    let nums: [i32] = [];
    let i = 0;
    while (i < 100) { nums.push(i + 1); i += 1; }
    let out: [i32] = ArrFlow<i32>::from_flow(src(nums).take(2)).collected();
    log.info(f"out n={out.len()} first={out[0]} last={out[1]}");
}
"#);
    assert_eq!(lines.len(), 2, "{lines:?}");
    assert!(lines[0].contains("stopped n=2"), "{lines:?}");
    assert!(lines[0].contains("last=2"), "{lines:?}");
    assert!(lines[0].contains("driven=3"), "{lines:?}");
    assert!(lines[1].contains("out n=2"), "{lines:?}");
    assert!(lines[1].contains("first=1"), "{lines:?}");
    assert!(lines[1].contains("last=2"), "{lines:?}");
}

#[test]
fn map_inference_fn_path_and_explicit_type_arg() {
    // the generic-method inference ladder: rung 1 — the bare fn-path
    // argument unifies against the declared param's fn type (R := i32
    // from the helper's return); the explicit `<i32>` spelling is the
    // checked half
    let lines = run(r#"
use flow::{ ArrFlow, Flow, IntoFlow, FromFlow };
use ink::{ Logger };

fn double(x: i32) -> i32 { return x * 2; }

fn src<T>(xs: [T]) -> Flow<T> {
    return Flow::new(fn (emit: fn(T) -> bool) -> nil {
        for (let x of xs) { if (!emit(x)) { return; } }
    });
}

entry fn main() -> nil {
    let log = Logger::new("flow");
    let nums: [i32] = [];
    nums.push(1); nums.push(2);
    // the bare fn path: `map(double)` infers R from double's return
    let a: [i32] = ArrFlow<i32>::from_flow(src(nums).map(double)).collected();
    // the explicit spelling
    let b: [i32] = ArrFlow<i32>::from_flow(src(nums).map<i32>(fn(x: i32) -> i32 { return x * 2; })).collected();
    log.info(f"a={a.len()} b={b.len()}");
}
"#);
    assert_eq!(lines, vec!["a=2 b=2"], "{lines:?}");
}

#[test]
fn unannotated_lambda_diagnoses_with_the_fix() {
    // the inference ladder's last rung is the diagnostic: an
    // unannotated lambda cannot drive the method's inference
    let mut program = rut_driver::Bundle::builder();
    let ink = rut_native::dir_pkgs(&root().join("rut/ink")).expect("ink");
    for p in ink.pkgs() {
        program = program.pkg(p.clone());
    }
    for p in unpacked_flow() {
        program = program.pkg(p);
    }
    program =
        program.pkg(rut_native::tree_pkg("calc_host").expect("the toolchain tree's rut/calc_host"));
    program = program.pkg(
        rut_driver::Pkg::builder(
            "app",
            r#"
use flow::{ ArrFlow, Flow, FromFlow };

fn src<T>(xs: [T]) -> Flow<T> {
    return Flow::new(fn (emit: fn(T) -> bool) -> nil {
        for (let x of xs) { if (!emit(x)) { return; } }
    });
}

entry fn main() -> nil {
    let nums: [i32] = [];
    let out: [i32] = ArrFlow<i32>::from_flow(src(nums).map(fn(x) { return x * 2; })).collected();
}
"#,
            rut_driver::Mode::Impl,
        )
        // the root declares the heads it names (the nameability law —
        // mounted-but-undeclared is D5)
        .manifest(rut_driver::Manifest::lib(
            "app",
            &["flow", "ink", "ink_host", "calc"],
        ))
        .build(),
    );
    let out = rut_driver::Session::builder()
        .bundle(program.build())
        .entrypoint("app")
        .build()
        .compile()
        .unwrap();
    assert!(
        out.graph.diags.iter().any(|d| {
            d.msg
                .contains("cannot infer `R` of `Flow::map` from an unannotated lambda")
                && d.msg.contains("annotate its parameters")
        }),
        "{:?}",
        out.graph
            .diags
            .iter()
            .map(|d| d.msg.clone())
            .collect::<Vec<_>>()
    );
}

#[test]
fn for_of_over_a_flow_is_refused() {
    // v31's cut, pinned on the package's own type: `for..of` takes a
    // sequence only (`[T]`, `map`, `str`, `bytes`) — a Flow is a user
    // type, the retired `[iterable]` desugar is now a refusal, and the
    // drive is the `iterate`/`for_each` member the cases above spell
    let mut program = rut_driver::Bundle::builder();
    let ink = rut_native::dir_pkgs(&root().join("rut/ink")).expect("ink");
    for p in ink.pkgs() {
        program = program.pkg(p.clone());
    }
    for p in unpacked_flow() {
        program = program.pkg(p);
    }
    program =
        program.pkg(rut_native::tree_pkg("calc_host").expect("the toolchain tree's rut/calc_host"));
    program = program.pkg(
        rut_driver::Pkg::builder(
            "app",
            r#"
use flow::{ ArrFlow, Flow, IntoFlow };

entry fn main() -> nil {
    let nums: [i32] = [];
    nums.push(1); nums.push(2);
    let pipe: Flow<i32> = Flow::new(fn (emit: fn(i32) -> bool) -> nil {
        for (let x of nums) { if (!emit(x)) { return; } }
    }).take(2);
    for (let x of pipe) {
        let _ = x;
    }
}
"#,
            rut_driver::Mode::Impl,
        )
        // the root declares the heads it names (the nameability law —
        // mounted-but-undeclared is D5)
        .manifest(rut_driver::Manifest::lib(
            "app",
            &["flow", "ink", "ink_host", "calc"],
        ))
        .build(),
    );
    let out = rut_driver::Session::builder()
        .bundle(program.build())
        .entrypoint("app")
        .build()
        .compile()
        .unwrap();
    assert!(
        out.graph.diags.iter().any(|d| {
            d.msg
                .contains("`for (let .. of ..)` needs a sequence — `Flow<i32>` is not one")
        }),
        "{:?}",
        out.graph
            .diags
            .iter()
            .map(|d| d.msg.clone())
            .collect::<Vec<_>>()
    );
}
