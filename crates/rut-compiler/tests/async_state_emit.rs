//! Async state-record law pins: only values live across an await live in the
//! state record, state ref fields carry an `init_bits` header bit, and the
//! release thunk uses O(1) scratch locals (no per-entry temp allocation).

use rut_compiler::{Compilation, Compiler, Manifest, ModuleSource, Spec, StagedPkg};

const BUILTIN_SRC: &str = "export intrinsic struct Future<T> {}\n\
export intrinsic function sleep(ms: u32) -> Future<nil>;\n";

fn spec(name: &str, hash: u64) -> Spec {
    Spec::of(name, hash).expect("a package name")
}

fn staged(name: &str, hash: u64, src: &str, engine_builtin: bool) -> StagedPkg {
    StagedPkg {
        spec: spec(name, hash),
        files: vec![ModuleSource::root(src.to_string())],
        manifest: Manifest::lib(name, &[]),
        declared_by: None,
        engine_builtin,
    }
}

fn compile(src: &str) -> Compilation {
    let app_spec = spec("test", 0);
    let mut compiler = Compiler::new();
    compiler.add_pkg(staged("builtin", 1, BUILTIN_SRC, true));
    compiler.add_pkg(staged("test", 0, src, false));
    let out = compiler.compile(&app_spec);
    assert!(
        out.diags().is_empty(),
        "{:?}",
        out.diags().iter().map(|d| &d.msg).collect::<Vec<_>>()
    );
    out
}

fn live_strings_src(n: usize) -> String {
    let mut src = String::from(
        "import { Future, sleep } from \"builtin\";\n\
         async function job() -> i32 {\n",
    );
    for i in 0..n {
        src.push_str(&format!("    let a{i} = \"s{i}\";\n"));
    }
    src.push_str("    let _ = await sleep(5);\n");
    for i in 0..n {
        src.push_str(&format!("    let _ = a{i};\n"));
    }
    src.push_str(
        "    return 0;\n\
         }\n\
         offer function main() -> i32 { return 0; }\n",
    );
    src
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

fn skip_leb(bytes: &[u8], at: &mut usize) {
    while bytes[*at] & 0x80 != 0 {
        *at += 1;
    }
    *at += 1;
}

fn read_name(bytes: &[u8], at: &mut usize) -> String {
    let n = read_u32(bytes, at) as usize;
    let s = String::from_utf8_lossy(&bytes[*at..*at + n]).into_owned();
    *at += n;
    s
}

struct WasmFunc {
    params: Vec<u8>,
    results: Vec<u8>,
    locals: u32,
    code: Vec<u8>,
}

fn parse_wasm(module: &[u8]) -> (Option<u32>, Vec<WasmFunc>) {
    let mut types: Vec<(Vec<u8>, Vec<u8>)> = Vec::new();
    let mut func_types: Vec<u32> = Vec::new();
    let mut codes: Vec<(u32, Vec<u8>)> = Vec::new();
    let mut value_release = None;
    let mut at = 8usize;
    while at < module.len() {
        let id = module[at];
        at += 1;
        let size = read_u32(module, &mut at) as usize;
        let end = at + size;
        match id {
            1 => {
                let count = read_u32(module, &mut at);
                for _ in 0..count {
                    let form = module[at];
                    at += 1;
                    assert_eq!(form, 0x60);
                    let np = read_u32(module, &mut at) as usize;
                    let params = module[at..at + np].to_vec();
                    at += np;
                    let nr = read_u32(module, &mut at) as usize;
                    let results = module[at..at + nr].to_vec();
                    at += nr;
                    types.push((params, results));
                }
            }
            2 => {
                let count = read_u32(module, &mut at);
                let mut fidx = 0u32;
                for _ in 0..count {
                    let _m = read_name(module, &mut at);
                    let field = read_name(module, &mut at);
                    let kind = module[at];
                    at += 1;
                    match kind {
                        0 => {
                            let _ty = read_u32(module, &mut at);
                            if field == "rut_runtime_value_release" {
                                value_release = Some(fidx);
                            }
                            fidx += 1;
                        }
                        1 => {
                            at += 1;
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
                        3 => at += 2,
                        other => panic!("unknown import kind {other}"),
                    }
                }
            }
            3 => {
                let count = read_u32(module, &mut at);
                for _ in 0..count {
                    func_types.push(read_u32(module, &mut at));
                }
            }
            10 => {
                let count = read_u32(module, &mut at);
                for _ in 0..count {
                    let bsize = read_u32(module, &mut at) as usize;
                    let body_end = at + bsize;
                    let groups = read_u32(module, &mut at);
                    let mut locals = 0u32;
                    for _ in 0..groups {
                        let n = read_u32(module, &mut at);
                        let _vt = module[at];
                        at += 1;
                        locals += n;
                    }
                    let code = module[at..body_end].to_vec();
                    at = body_end;
                    codes.push((locals, code));
                }
            }
            _ => {}
        }
        at = end;
    }
    let mut funcs = Vec::new();
    for ((locals, code), ty) in codes.into_iter().zip(func_types) {
        let (params, results) = types[ty as usize].clone();
        funcs.push(WasmFunc {
            params,
            results,
            locals,
            code,
        });
    }
    (value_release, funcs)
}

fn release_func(module: &[u8]) -> (u32, WasmFunc) {
    let (value_release, funcs) = parse_wasm(module);
    let idx = value_release.expect("value_release import");
    let releases: Vec<WasmFunc> = funcs
        .into_iter()
        .filter(|f| f.params == [0x7f] && f.results.is_empty())
        .collect();
    assert_eq!(releases.len(), 1, "exactly one async release thunk");
    (idx, releases.into_iter().next().unwrap())
}

fn count_calls_and_ands(body: &[u8], want: u32) -> (usize, usize) {
    let mut at = 0usize;
    let mut calls = 0usize;
    let mut ands = 0usize;
    while at < body.len() {
        let op = body[at];
        at += 1;
        match op {
            0x00 | 0x05 | 0x0b | 0x0f | 0x45 | 0x50..=0x5a | 0x71 | 0x72 | 0x7c | 0x7d => {
                if op == 0x71 {
                    ands += 1;
                }
            }
            0x04 => {
                assert_eq!(body[at], 0x40);
                at += 1;
            }
            0x10 => {
                let idx = read_u32(body, &mut at);
                if idx == want {
                    calls += 1;
                }
            }
            0x20 | 0x21 | 0x23 | 0x24 => {
                let _ = read_u32(body, &mut at);
            }
            0x28 | 0x36 => {
                let _ = read_u32(body, &mut at);
                let _ = read_u32(body, &mut at);
            }
            0x41 | 0x42 => skip_leb(body, &mut at),
            other => panic!("unexpected release-body opcode {other:#x} at {}", at - 1),
        }
    }
    (calls, ands)
}

#[test]
fn live_string_locals_across_await_emit_at_boundary_and_scale() {
    // 42 live str locals sat at the old 128 ref-slot boundary; 43 crossed it
    // (131 ref slots) and failed the scratch pool; 200 needs a multi-word
    // init_bits bitset and a 200-field state record.
    for n in [42usize, 43, 200] {
        let out = compile(&live_strings_src(n));
        let emitted = out
            .emit_wasm()
            .unwrap_or_else(|e| panic!("{n} live str locals should emit: {e}"));
        let (release_idx, rel) = release_func(&emitted.module);
        let (calls, ands) = count_calls_and_ands(&rel.code, release_idx);
        assert!(
            calls >= n && calls <= n + 8,
            "{n} live refs: release entries {calls} should track only live state refs"
        );
        assert!(ands > 0, "release thunk must guard fields by init bits");
    }
}

#[test]
fn dead_pre_await_expression_temps_stay_per_poll_locals() {
    let mut src = String::from(
        "import { Future, sleep } from \"builtin\";\n\
         function discard(s: str) -> nil { }\n\
         async function job() -> i32 {\n\
             let live = \"keep\";\n",
    );
    for i in 0..160 {
        src.push_str(&format!("    discard(\"dead{i}\");\n"));
    }
    src.push_str(
        "    let _ = await sleep(5);\n\
             let _ = live;\n\
             return 0;\n\
         }\n\
         offer function main() -> i32 { return 0; }\n",
    );
    let out = compile(&src);
    let emitted = out.emit_wasm().expect("dead temps must not enter state");
    let (release_idx, rel) = release_func(&emitted.module);
    let (calls, _) = count_calls_and_ands(&rel.code, release_idx);
    assert!(
        calls <= 6,
        "160 dead pre-await temps must stay locals, found {calls} release entries"
    );
    assert!(calls >= 1, "the one live ref must be released");
}

#[test]
fn conditional_ref_across_await_tracks_init_bits() {
    let src = "import { Future, sleep } from \"builtin\";\n\
         async function cond(c: bool) -> ?str {\n\
             let p: ?str = if (c) {\n\
                 let _ = await sleep(5);\n\
                 \"yes\"\n\
             } else {\n\
                 nil\n\
             };\n\
             return p;\n\
         }\n\
         offer function main() -> i32 { return 0; }\n";
    let out = compile(src);
    let emitted = out.emit_wasm().expect("conditional ref across await emits");
    let (release_idx, rel) = release_func(&emitted.module);
    let (calls, ands) = count_calls_and_ands(&rel.code, release_idx);
    assert!(calls >= 1, "the conditional state ref has a release entry");
    assert!(
        ands > 0,
        "the release thunk checks the init bit before releasing"
    );
}

#[test]
fn release_thunk_scratch_locals_do_not_grow_with_entries() {
    let small = compile(&live_strings_src(1));
    let small_emit = small.emit_wasm().expect("one-ref fixture emits");
    let (_, small_rel) = release_func(&small_emit.module);
    let big = compile(&live_strings_src(200));
    let big_emit = big.emit_wasm().expect("200-ref fixture emits");
    let (_, big_rel) = release_func(&big_emit.module);
    assert_eq!(
        small_rel.locals, big_rel.locals,
        "release thunk locals must be O(1), not one per entry"
    );
    assert!(
        big_rel.locals <= 300,
        "release thunk keeps the fixed scratch pools (got {})",
        big_rel.locals
    );
}
