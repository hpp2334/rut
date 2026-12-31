//! Compiler wasm-backend law pins: fuel checkpoints render in every
//! generated function and at loop body entries, async poll/await/return
//! boundaries carry self-cancellation checks with state release, capture
//! cells are keyed rows, and `resolve` passes full 64-bit value bits.

use std::path::Path;

use rut_compiler::{Compilation, Compiler, Manifest, ModuleSource, Spec, StagedPkg};

fn spec(name: &str, hash: u64) -> Spec {
    Spec::of(name, hash).expect("a package name")
}

fn builtin(src: &str) -> StagedPkg {
    StagedPkg {
        spec: spec("builtin", 1),
        files: vec![ModuleSource::root(src.to_string())],
        manifest: Manifest::lib("builtin", &[]),
        declared_by: None,
        engine_builtin: true,
    }
}

fn app(src: &str) -> StagedPkg {
    StagedPkg {
        spec: spec("test", 0),
        files: vec![ModuleSource::root(src.to_string())],
        manifest: Manifest::lib("test", &[]),
        declared_by: None,
        engine_builtin: false,
    }
}

fn compile(builtin_src: Option<&str>, app_src: &str) -> Compilation {
    let app_spec = spec("test", 0);
    let mut compiler = Compiler::new();
    if let Some(b) = builtin_src {
        compiler.add_pkg(builtin(b));
    }
    compiler.add_pkg(app(app_src));
    compiler.compile(&app_spec)
}

fn read_u32(bytes: &[u8], at: &mut usize) -> u32 {
    let mut out = 0u32;
    let mut shift = 0u32;
    loop {
        let b = bytes[*at];
        *at += 1;
        out |= ((b & 0x7f) as u32) << shift;
        if b & 0x80 == 0 {
            return out;
        }
        shift += 7;
    }
}

fn read_name(bytes: &[u8], at: &mut usize) -> String {
    let n = read_u32(bytes, at) as usize;
    let s = String::from_utf8_lossy(&bytes[*at..*at + n]).into_owned();
    *at += n;
    s
}

fn code_bodies(module: &[u8]) -> Vec<Vec<u8>> {
    let mut at = 8usize;
    let mut out = Vec::new();
    while at < module.len() {
        let id = module[at];
        at += 1;
        let size = read_u32(module, &mut at) as usize;
        let end = at + size;
        if id == 10 {
            let count = read_u32(module, &mut at);
            for _ in 0..count {
                let bsize = read_u32(module, &mut at) as usize;
                out.push(module[at..at + bsize].to_vec());
                at += bsize;
            }
        }
        at = end;
    }
    out
}

fn func_import_index(module: &[u8], field: &str) -> Option<u32> {
    let mut at = 8usize;
    while at < module.len() {
        let id = module[at];
        at += 1;
        let size = read_u32(module, &mut at) as usize;
        let end = at + size;
        if id == 2 {
            let count = read_u32(module, &mut at);
            let mut fidx = 0u32;
            for _ in 0..count {
                let _m = read_name(module, &mut at);
                let f = read_name(module, &mut at);
                let kind = module[at];
                at += 1;
                match kind {
                    0 => {
                        let _ty = read_u32(module, &mut at);
                        if f == field {
                            return Some(fidx);
                        }
                        fidx += 1;
                    }
                    1 => {
                        at += 1; // reftype
                        let flags = read_u32(module, &mut at);
                        let _min = read_u32(module, &mut at);
                        if flags & 1 != 0 {
                            let _max = read_u32(module, &mut at);
                        }
                    }
                    2 => {
                        let flags = read_u32(module, &mut at);
                        let _min = read_u32(module, &mut at);
                        if flags & 1 != 0 {
                            let _max = read_u32(module, &mut at);
                        }
                    }
                    3 => {
                        at += 2; // valtype + mutability
                    }
                    other => panic!("unknown import kind {other}"),
                }
            }
            return None;
        }
        at = end;
    }
    None
}

fn leb(mut v: u32) -> Vec<u8> {
    let mut out = Vec::new();
    loop {
        let mut b = (v & 0x7f) as u8;
        v >>= 7;
        if v != 0 {
            b |= 0x80;
        }
        out.push(b);
        if v == 0 {
            return out;
        }
    }
}

fn contains_seq(hay: &[u8], needle: &[u8]) -> bool {
    hay.windows(needle.len()).any(|w| w == needle)
}

fn count_seq(hay: &[u8], needle: &[u8]) -> usize {
    hay.windows(needle.len()).filter(|w| *w == needle).count()
}

fn call_seq(idx: u32) -> Vec<u8> {
    let mut v = vec![0x10];
    v.extend(leb(idx));
    v
}

const FUEL_UNBOUNDED_CHECK: [u8; 5] = [0x23, 0x00, 0x42, 0x00, 0x53];
const FUEL_COST_CHECK: [u8; 5] = [0x23, 0x00, 0x42, 0x01, 0x53];

fn rich_source() -> (&'static str, &'static str) {
    let builtin_src = "export intrinsic struct Future<T> {}\n\
export intrinsic struct DisposalContext {}\n\
export intrinsic function sleep(ms: u32) -> Future<nil>;\n";
    let src = "import { Future, sleep, DisposalContext } from \"builtin\";\n\
interface I { function m(self) -> i32; }\n\
struct S implement I { x: i32; public function m(self) -> i32 { return self.x; } }\n\
struct D { public n: i32; [disposal] function dispose(self, cx: DisposalContext) { } }\n\
function add(x: i32) -> i32 { return x + 1; }\n\
async function job() -> i32 { let _ = await sleep(1); return 1; }\n\
offer function main() -> i32 {\n\
    let a: I = S { x: 1 };\n\
    let d = D { n: 2 };\n\
    let f = add;\n\
    let g = function (v: i32) -> i32 { return v; };\n\
    let _ = a.m();\n\
    return f(g(1)) + d.n;\n\
}\n";
    (builtin_src, src)
}

#[test]
fn every_generated_function_renders_an_entry_fuel_tick() {
    let (bsrc, src) = rich_source();
    let out = compile(Some(bsrc), src);
    assert!(
        out.diags().is_empty(),
        "{:?}",
        out.diags().iter().map(|d| &d.msg).collect::<Vec<_>>()
    );
    let emitted = out.emit_wasm().expect("the rich fixture emits");
    let bodies = code_bodies(&emitted.module);
    assert!(
        bodies.len() >= 8,
        "the fixture exercises generated helpers, found {} functions",
        bodies.len()
    );
    let fuel_idx = func_import_index(&emitted.module, "rut_runtime_fuel_exhausted")
        .expect("fuel exhausted import");
    let call = call_seq(fuel_idx);
    for (i, body) in bodies.iter().enumerate() {
        assert!(
            contains_seq(body, &FUEL_UNBOUNDED_CHECK),
            "function #{i} has no fuel entry checkpoint"
        );
        assert!(
            contains_seq(body, &FUEL_COST_CHECK),
            "function #{i} has no cost-1 fuel render"
        );
        assert!(
            contains_seq(body, &call),
            "function #{i} does not call rut_runtime_fuel_exhausted"
        );
        assert!(
            contains_seq(body, &[call[0], call[1], 0x00]),
            "function #{i} does not trap after the fuel hook (unreachable)"
        );
    }
}

#[test]
fn loop_body_entries_place_extra_fuel_ticks() {
    let simple = compile(None, "offer function main() -> i32 { return 0; }\n");
    assert!(simple.diags().is_empty(), "{:?}", simple.diags());
    let simple_emit = simple.emit_wasm().expect("simple emits");
    let simple_ticks: usize = code_bodies(&simple_emit.module)
        .iter()
        .map(|b| count_seq(b, &FUEL_UNBOUNDED_CHECK))
        .sum();
    let looped = compile(
        None,
        "offer function main() -> i32 {\n\
         let i = 0;\n\
         while (i < 3) { i = i + 1; }\n\
         return i;\n\
         }\n",
    );
    assert!(looped.diags().is_empty(), "{:?}", looped.diags());
    let loop_emit = looped.emit_wasm().expect("loop emits");
    let bodies = code_bodies(&loop_emit.module);
    let loop_ticks: usize = bodies
        .iter()
        .map(|b| count_seq(b, &FUEL_UNBOUNDED_CHECK))
        .sum();
    assert!(
        loop_ticks > simple_ticks,
        "loop body placement adds a checkpoint: simple={simple_ticks}, loop={loop_ticks}"
    );
    assert!(
        bodies
            .iter()
            .any(|b| count_seq(b, &FUEL_UNBOUNDED_CHECK) >= 2),
        "a looped function carries both its entry tick and its loop body tick"
    );
}

#[test]
fn async_poll_checks_self_cancellation_at_entry_await_and_return() {
    let bsrc = "export intrinsic struct Future<T> {}\n\
export intrinsic function sleep(ms: u32) -> Future<nil>;\n";
    let src = "import { Future, sleep } from \"builtin\";\n\
async function job() -> i32 { let _ = await sleep(1); return 1; }\n\
offer function main() -> i32 { return 0; }\n";
    let out = compile(Some(bsrc), src);
    assert!(
        out.diags().is_empty(),
        "{:?}",
        out.diags().iter().map(|d| &d.msg).collect::<Vec<_>>()
    );
    let emitted = out.emit_wasm().expect("async fixture emits");
    let cancelled =
        func_import_index(&emitted.module, "rut_runtime_future_cancelled").expect("cancel check");
    let seq = call_seq(cancelled);
    let total: usize = code_bodies(&emitted.module)
        .iter()
        .map(|b| count_seq(b, &seq))
        .sum();
    assert!(
        total >= 3,
        "entry, await and return boundaries each check future_cancelled (found {total})"
    );
    let lowered =
        std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("src/wasm/lower.rs"))
            .expect("lower.rs");
    assert!(
        lowered.contains("Stmt::CancelCheck") && lowered.contains("RuntimeIntrinsic::CancelCheck"),
        "the typed CancelCheck intrinsic lowers to the poll cancel check"
    );
}

#[test]
fn resolve_passes_full_value_bits_and_emits() {
    let bsrc = "export intrinsic struct Future<T> {}\n\
export intrinsic function completer<T>() -> Future<T>;\n\
export intrinsic function resolve<T>(f: Future<T>, v: T) -> bool;\n";
    let src = "import { Future, completer, resolve } from \"builtin\";\n\
offer function main() -> i32 {\n\
    let f: Future<i64> = completer<i64>();\n\
    let v: i64 = 1234567890123i64;\n\
    let ok = resolve(f, v);\n\
    if (ok) { return 1; }\n\
    return 0;\n\
}\n";
    let out = compile(Some(bsrc), src);
    assert!(
        out.diags().is_empty(),
        "{:?}",
        out.diags().iter().map(|d| &d.msg).collect::<Vec<_>>()
    );
    let emitted = out.emit_wasm().expect("resolve fixture emits");
    assert!(
        func_import_index(&emitted.module, "rut_runtime_resolve").is_some(),
        "resolve lowers to the 64-bit runtime ABI"
    );
    let lower =
        std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("src/wasm/lower.rs"))
            .expect("lower.rs");
    assert!(
        lower.contains("RArg::Bits(v, vty)") && !lower.contains("LowI32"),
        "resolve passes full value bits, never the low i32 truncation"
    );
}

#[test]
fn interface_adapters_allow_static_open_shape_signatures() {
    let nested = "struct Flow { drive: function(i32) -> bool; n: i32; }\n\
interface J { function take(f: Flow) -> Flow; }\n\
struct S implement J { public function take(f: Flow) -> Flow { return f; } }\n\
offer function main() -> i32 { return 0; }\n";
    let async_iface = "interface Ticker { async function tick(self) -> u32; }\n\
struct C implement Ticker { public async function tick(self) -> u32 { return 1; } }\n\
offer function main() -> i32 { return 0; }\n";
    let open_return = "interface I { function pick(self) -> I; }\n\
struct S implement I { public function pick(self) -> I { return self; } }\n\
offer function main() -> i32 { return 0; }\n";
    for (label, src) in [
        ("callback-carrying struct", nested),
        ("async interface Future<T> return", async_iface),
        ("direct open interface return", open_return),
    ] {
        let out = compile(None, src);
        assert!(
            out.diags().is_empty(),
            "{label}: {:?}",
            out.diags().iter().map(|d| &d.msg).collect::<Vec<_>>()
        );
        assert!(
            out.emit_wasm().is_ok(),
            "{label}: statically dispatched interface adapter emits"
        );
    }
}

#[test]
fn offers_and_host_rows_still_refuse_unsupported_signatures() {
    // Offers and host rows keep the strict packet-shape rule; their
    // declaration/crossing gates refuse a non-crossing shape before emit.
    let offer = "struct Flow { drive: function(i32) -> bool; n: i32; }\n\
offer function bad(f: Flow) -> i32 { return 0; }\n";
    let out = compile(None, offer);
    let diag = out
        .diags()
        .iter()
        .find(|d| d.msg.contains("cross the host boundary"))
        .unwrap_or_else(|| {
            panic!(
                "{:?}",
                out.diags().iter().map(|d| &d.msg).collect::<Vec<_>>()
            )
        });
    assert!(
        diag.msg.contains("`[T]`") && diag.msg.contains("`map<K, V>`"),
        "the offer refusal names the whole crossing set: {}",
        diag.msg
    );

    let host = "export host function bad(f: function(str) -> bool) -> i32;\noffer function main() -> i32 { return 0; }\n";
    let out = compile(None, host);
    let diag = out
        .diags()
        .iter()
        .find(|d| d.msg.contains("not a crossing type"))
        .unwrap_or_else(|| {
            panic!(
                "{:?}",
                out.diags().iter().map(|d| &d.msg).collect::<Vec<_>>()
            )
        });
    assert!(
        diag.msg.contains("`[T]`") && diag.msg.contains("`map<K, V>`"),
        "the host refusal names the whole crossing set: {}",
        diag.msg
    );

    // Arrays and maps now cross: an offer carrying them compiles and its
    // packet adapter emits.
    let ok = "offer function take(xs: [str], m: map<str, i32>) -> [str] { return xs; }\n\
offer function main() -> i32 { return 0; }\n";
    let out = compile(None, ok);
    assert!(
        out.diags().is_empty(),
        "{:?}",
        out.diags().iter().map(|d| &d.msg).collect::<Vec<_>>()
    );
    assert!(out.emit_wasm().is_ok(), "the array/map offer emits");
}

#[test]
fn capture_cell_rows_are_keyed_and_labelled_in_the_emitted_module() {
    let out = compile(
        None,
        "offer function main() -> i32 { let x = 1; let y = function() -> i32 { return x; }; return y(); }\n",
    );
    assert!(
        out.diags().is_empty(),
        "{:?}",
        out.diags().iter().map(|d| &d.msg).collect::<Vec<_>>()
    );
    let emitted = out.emit_wasm().expect("closure fixture emits");
    assert!(
        contains_seq(&emitted.module, b"#cell@x@"),
        "the keyed CaptureCell row label is emitted from the linked type table"
    );
}
