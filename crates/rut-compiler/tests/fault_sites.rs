//! Fault-site law: `GuardSite` updates are emitted only immediately before
//! fallible operations (with that operation's span/trace metadata), never
//! around pure statements or restored after expressions, and actual trap
//! sites still name their source position.

use rut_abi::layout::STATIC_BASE;
use rut_abi::static_data::{
    header_offset, trace_site_offset, STATIC_DATA_MAGIC, STATIC_DATA_VERSION, TRACE_SITE_DESC_BYTES,
};
use rut_compiler::{Compilation, Compiler, Manifest, ModuleSource, Spec, StagedPkg};
use wasmparser::{DataKind, Operator, Parser, Payload, TypeRef};

fn compile(src: &str) -> Compilation {
    let spec = Spec::of("test", 0).expect("a package name");
    let mut compiler = Compiler::new();
    compiler.add_pkg(StagedPkg {
        spec: spec.clone(),
        files: vec![ModuleSource::root(src.to_string())],
        manifest: Manifest::lib("test", &[]),
        declared_by: None,
        engine_builtin: false,
    });
    compiler.compile(&spec)
}

fn emitted_module(src: &str, what: &str) -> Vec<u8> {
    let out = compile(src);
    assert!(
        out.diags().is_empty(),
        "{what} diagnostics: {:?}",
        out.diags().iter().map(|d| &d.msg).collect::<Vec<_>>()
    );
    out.emit_wasm()
        .unwrap_or_else(|e| panic!("{what} emits: {e}"))
        .module
}

fn compile_with_builtin(builtin_src: &str, app_src: &str) -> Compilation {
    let builtin = Spec::of("builtin", 1).expect("builtin spec");
    let app = Spec::of("test", 0).expect("app spec");
    let mut compiler = Compiler::new();
    compiler.add_pkg(StagedPkg {
        spec: builtin,
        files: vec![ModuleSource::root(builtin_src.to_string())],
        manifest: Manifest::lib("builtin", &[]),
        declared_by: None,
        engine_builtin: true,
    });
    compiler.add_pkg(StagedPkg {
        spec: app.clone(),
        files: vec![ModuleSource::root(app_src.to_string())],
        manifest: Manifest::lib("test", &[]),
        declared_by: None,
        engine_builtin: false,
    });
    compiler.compile(&app)
}

fn emitted_module_with_builtin(builtin_src: &str, app_src: &str, what: &str) -> Vec<u8> {
    let out = compile_with_builtin(builtin_src, app_src);
    assert!(
        out.diags().is_empty(),
        "{what} diagnostics: {:?}",
        out.diags().iter().map(|d| &d.msg).collect::<Vec<_>>()
    );
    out.emit_wasm()
        .unwrap_or_else(|e| panic!("{what} emits: {e}"))
        .module
}

fn u32_at(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
}

fn static_image(module: &[u8]) -> Vec<u8> {
    let mut found = None;
    for payload in Parser::new(0).parse_all(module) {
        let Payload::DataSection(sec) = payload.expect("valid wasm payload") else {
            continue;
        };
        for d in sec {
            let d = d.expect("valid data segment");
            let DataKind::Active { offset_expr, .. } = d.kind else {
                continue;
            };
            let mut ops = offset_expr.get_operators_reader();
            let offset = match ops.read().expect("data offset op") {
                Operator::I32Const { value } => value,
                _ => continue,
            };
            if offset as u32 == STATIC_BASE {
                found = Some(d.data.to_vec());
            }
        }
    }
    let bytes = found.expect("active static-data segment");
    assert!(bytes.len() >= 96, "static header present");
    assert_eq!(u32_at(&bytes, header_offset::MAGIC), STATIC_DATA_MAGIC);
    assert_eq!(u32_at(&bytes, header_offset::VERSION), STATIC_DATA_VERSION);
    bytes
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct TraceSite {
    line: u32,
    col: u32,
    call_site: u32,
}

fn trace_sites(static_bytes: &[u8]) -> Vec<TraceSite> {
    let count = u32_at(static_bytes, header_offset::TRACE_SITE_COUNT) as usize;
    let off = u32_at(static_bytes, header_offset::TRACE_SITES_OFF);
    if count == 0 {
        return Vec::new();
    }
    let base = (off - STATIC_BASE) as usize;
    (0..count)
        .map(|i| {
            let at = base + i * TRACE_SITE_DESC_BYTES;
            TraceSite {
                line: u32_at(static_bytes, at + trace_site_offset::LINE),
                col: u32_at(static_bytes, at + trace_site_offset::COL),
                call_site: u32_at(static_bytes, at + trace_site_offset::CALL_SITE),
            }
        })
        .collect()
}

fn import_func_names(module: &[u8]) -> Vec<String> {
    let mut names = Vec::new();
    for payload in Parser::new(0).parse_all(module) {
        if let Payload::ImportSection(reader) = payload.expect("valid wasm payload") {
            for import in reader {
                let import = import.expect("valid import");
                if matches!(import.ty, TypeRef::Func(_)) {
                    names.push(import.name.to_string());
                }
            }
        }
    }
    names
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Op {
    I32Const(i32),
    Call(u32),
    Other,
}

#[derive(Default, Debug)]
struct BodyCalls {
    ops: Vec<Op>,
    site_sets: usize,
    fault_pending: usize,
    guard_triples: Vec<(i32, i32, i32)>,
}

impl BodyCalls {
    fn calls<'a>(&self, names: &'a [String]) -> Vec<&'a str> {
        self.ops
            .iter()
            .filter_map(|op| match *op {
                Op::Call(idx) => Some(names.get(idx as usize).map(String::as_str).unwrap_or("")),
                _ => None,
            })
            .collect()
    }
}

fn parse_bodies(module: &[u8]) -> (Vec<String>, Vec<BodyCalls>) {
    let names = import_func_names(module);
    let mut out = Vec::new();
    for payload in Parser::new(0).parse_all(module) {
        let Payload::CodeSectionEntry(body) = payload.expect("valid wasm payload") else {
            continue;
        };
        let mut ops = body.get_operators_reader().expect("operator reader");
        let mut parsed = BodyCalls::default();
        let mut recent_i32: Vec<i32> = Vec::new();
        while !ops.eof() {
            let op = ops.read().expect("valid operator");
            let simple = match op {
                Operator::I32Const { value } => Op::I32Const(value),
                Operator::Call { function_index } => Op::Call(function_index),
                _ => Op::Other,
            };
            parsed.ops.push(simple);
            match simple {
                Op::I32Const(v) => recent_i32.push(v),
                Op::Call(idx) => {
                    let name = names.get(idx as usize).map(String::as_str).unwrap_or("");
                    match name {
                        "rut_runtime_site_set" => {
                            parsed.site_sets += 1;
                            assert!(
                                recent_i32.len() >= 3,
                                "site_set carries span_start/span_end/trace_meta"
                            );
                            let n = recent_i32.len();
                            parsed.guard_triples.push((
                                recent_i32[n - 3],
                                recent_i32[n - 2],
                                recent_i32[n - 1],
                            ));
                        }
                        "rut_runtime_fault_pending" => parsed.fault_pending += 1,
                        _ => {}
                    }
                    recent_i32.clear();
                }
                Op::Other => recent_i32.clear(),
            }
        }
        out.push(parsed);
    }
    (names, out)
}

fn total_counts(bodies: &[BodyCalls]) -> (usize, usize) {
    bodies
        .iter()
        .fold((0, 0), |(s, f), b| (s + b.site_sets, f + b.fault_pending))
}

fn guard_site_set_pos(
    body: &BodyCalls,
    names: &[String],
    span_start: i32,
    span_end: i32,
) -> Option<usize> {
    let site_set = names.iter().position(|n| n == "rut_runtime_site_set")? as u32;
    (3..body.ops.len()).find(|&i| {
        body.ops[i] == Op::Call(site_set)
            && body.ops[i - 3] == Op::I32Const(span_start)
            && body.ops[i - 2] == Op::I32Const(span_end)
    })
}

fn next_call(body: &BodyCalls, from: usize) -> Option<(usize, u32)> {
    body.ops
        .iter()
        .enumerate()
        .skip(from)
        .find_map(|(i, op)| match *op {
            Op::Call(idx) => Some((i, idx)),
            _ => None,
        })
}

fn call_positions(body: &BodyCalls, names: &[String], wanted: &str) -> Vec<usize> {
    body.ops
        .iter()
        .enumerate()
        .filter_map(|(i, op)| match *op {
            Op::Call(idx) if names.get(idx as usize).map(String::as_str) == Some(wanted) => Some(i),
            _ => None,
        })
        .collect()
}

/// True when the nearest preceding call before `pos` (ignoring a GuardSite
/// tail's `trace_site`) is the `site_set` half of a GuardSite.
fn has_guard_before(body: &BodyCalls, names: &[String], pos: usize) -> bool {
    let mut i = pos;
    while i > 0 {
        i -= 1;
        if let Op::Call(idx) = body.ops[i] {
            let name = names.get(idx as usize).map(String::as_str).unwrap_or("");
            if name == "rut_runtime_trace_site" {
                continue;
            }
            return name == "rut_runtime_site_set";
        }
    }
    false
}

/// True when a `check_fault` branch follows the call before the next
/// GuardSite boundary.
fn has_check_fault_after(body: &BodyCalls, names: &[String], pos: usize) -> bool {
    for op in body.ops.iter().skip(pos + 1) {
        if let Op::Call(idx) = *op {
            let name = names.get(idx as usize).map(String::as_str).unwrap_or("");
            if name == "rut_runtime_fault_pending" {
                return true;
            }
            if name == "rut_runtime_site_set" {
                return false;
            }
        }
    }
    false
}

fn assert_pure_runtime_call(body: &BodyCalls, names: &[String], wanted: &str) -> usize {
    let positions = call_positions(body, names, wanted);
    assert!(
        !positions.is_empty(),
        "fixture must lower through {wanted}: {:?}",
        body.calls(names)
    );
    for pos in &positions {
        assert!(
            !has_guard_before(body, names, *pos),
            "{wanted} emitted a GuardSite before a pure runtime call"
        );
        assert!(
            !has_check_fault_after(body, names, *pos),
            "{wanted} emitted a check_fault branch after a pure runtime call"
        );
    }
    positions.len()
}

/// `pairs` iterations of a pure `let` plus a pure local-read expression
/// statement: two statements and one expression per iteration, no fallible
/// operation of any kind.
fn pure_source(pairs: usize) -> String {
    let mut src = String::from("function pure() -> i32 {\n");
    for i in 0..pairs {
        src.push_str(&format!("    let v{i} = {i};\n"));
        src.push_str(&format!("    v{i};\n"));
    }
    src.push_str("    return 0;\n}\n");
    src
}

#[test]
fn pure_statements_emit_no_per_statement_guards_and_grow_linearly() {
    let minimal = emitted_module("function pure() -> i32 { return 0; }\n", "minimal");
    let hundred = emitted_module(&pure_source(100), "100 pure pairs");
    let two_hundred = emitted_module(&pure_source(200), "200 pure pairs");

    for (label, module) in [
        ("minimal", &minimal),
        ("100", &hundred),
        ("200", &two_hundred),
    ] {
        let (_names, bodies) = parse_bodies(module);
        let (site_sets, fault_pending) = total_counts(&bodies);
        // The mandatory function-entry fuel tick is the one and only guard;
        // pure statements add none and generate no fault branch at all.
        assert_eq!(
            site_sets, 1,
            "{label} pure body must have only the entry fuel-tick guard, got {site_sets}"
        );
        assert_eq!(
            fault_pending, 0,
            "{label} pure body generated a check_fault branch: {fault_pending}"
        );
    }

    let d100 = hundred.len().saturating_sub(minimal.len());
    let d200 = two_hundred.len().saturating_sub(minimal.len());
    // Each iteration is two statements; budget is 96 B per statement.
    assert!(
        d200 <= 96 * 2 * 200,
        "400 pure statements grew {d200} bytes over minimal ({} bytes/statement; budget 96)",
        d200 / 400
    );
    assert!(
        d200 <= 2 * d100 + 1024,
        "pure statement growth is not linear: d100={d100}, d200={d200}"
    );
    assert!(
        d100 > 0 && d200 > 0,
        "pure fixture emits code: {d100}, {d200}"
    );
}

#[test]
fn pure_field_read_write_and_capture_reads_emit_no_guard_or_fault_branch() {
    let read_src = "struct Point { public x: i32; }\n\
function read_field(p: Point) -> i32 {\n\
    return p.x;\n\
}\n";
    let module = emitted_module(read_src, "field read");
    let (names, bodies) = parse_bodies(&module);
    let read_body = bodies
        .iter()
        .find(|b| b.calls(&names).contains(&"rut_runtime_value_field_get"))
        .expect("field-read function body");
    assert_pure_runtime_call(read_body, &names, "rut_runtime_value_field_get");
    assert_eq!(
        read_body.site_sets, 1,
        "pure field read must have only the entry fuel-tick guard"
    );
    assert_eq!(
        read_body.fault_pending, 0,
        "pure field read must have no fault branch"
    );
    assert!(
        !read_body
            .calls(&names)
            .contains(&"rut_runtime_value_field_set"),
        "the field-read selector stays distinct from the field-write fixture"
    );

    let write_src = "struct Point { public x: i32; }\n\
function write_field(p: Point, v: i32) -> i32 {\n\
    p.x = v;\n\
    return p.x;\n\
}\n";
    let module = emitted_module(write_src, "field write");
    let (names, bodies) = parse_bodies(&module);
    let write_body = bodies
        .iter()
        .find(|b| b.calls(&names).contains(&"rut_runtime_value_field_set"))
        .expect("field-write function body");
    assert_pure_runtime_call(write_body, &names, "rut_runtime_value_field_set");
    assert_pure_runtime_call(write_body, &names, "rut_runtime_value_field_get");
    assert_eq!(
        write_body.site_sets, 1,
        "pure field write must have only the entry fuel-tick guard"
    );
    assert_eq!(
        write_body.fault_pending, 0,
        "pure field write must have no fault branch"
    );

    let capture_src = "function capture_reader() -> str {\n\
    let x = \"captured\";\n\
    let f = function() -> str { return x; };\n\
    return f();\n\
}\n";
    let module = emitted_module(capture_src, "captured local read");
    let (names, bodies) = parse_bodies(&module);
    let clean_capture_read = bodies.iter().find(|b| {
        let calls = b.calls(&names);
        calls.contains(&"rut_runtime_value_field_get") && b.site_sets == 1 && b.fault_pending == 0
    });
    assert!(
        clean_capture_read.is_some(),
        "captured-local read body must use field_get with no extra guard or fault branch: {:?}",
        bodies
            .iter()
            .map(|b| (b.site_sets, b.fault_pending, b.calls(&names)))
            .collect::<Vec<_>>()
    );
    let capture_read = clean_capture_read.unwrap();
    assert_pure_runtime_call(capture_read, &names, "rut_runtime_value_field_get");
}

#[test]
fn pure_lengths_and_enum_member_emit_no_guard_or_fault_branch() {
    let src = "enum Color { Red, Blue }\n\
function pure_lens(s: str, a: [i32], m: map<i32, i32>) -> i32 {\n\
    let n = s.len();\n\
    a.len();\n\
    m.len();\n\
    return n;\n\
}\n\
function pure_str_iter(s: str) -> i32 {\n\
    for (const ch of s) { return 1; }\n\
    return 0;\n\
}\n\
function pick(c: Color) -> i32 {\n\
    return when (c) {\n\
        Color::Red -> 1,\n\
        Color::Blue -> 2,\n\
    };\n\
}\n";
    let module = emitted_module(src, "pure lengths and enum member");
    let (names, bodies) = parse_bodies(&module);
    let lens = bodies
        .iter()
        .find(|b| b.calls(&names).contains(&"rut_runtime_value_array_len"))
        .expect("length function body");
    assert_pure_runtime_call(lens, &names, "rut_runtime_value_array_len");
    assert_pure_runtime_call(lens, &names, "rut_runtime_value_map_len");
    assert_eq!(
        lens.site_sets, 1,
        "pure str/array/map len must have only the entry fuel-tick guard"
    );
    assert_eq!(
        lens.fault_pending, 0,
        "pure str/array/map len must have no fault branch"
    );

    let str_iter = bodies
        .iter()
        .find(|b| b.calls(&names).contains(&"rut_runtime_value_str_len"))
        .expect("str for-of body");
    assert_pure_runtime_call(str_iter, &names, "rut_runtime_value_str_len");

    let pick = bodies
        .iter()
        .find(|b| b.calls(&names).contains(&"rut_runtime_value_enum_member"))
        .expect("enum pattern body");
    assert_pure_runtime_call(pick, &names, "rut_runtime_value_enum_member");
    assert_eq!(
        pick.site_sets, 1,
        "pure enum pattern must have only the entry fuel-tick guard"
    );
    assert_eq!(
        pick.fault_pending, 0,
        "pure enum pattern must have no fault branch"
    );
}

#[test]
fn pure_weak_stacktrace_and_reflect_exports_emit_no_guard_or_fault_branch() {
    let builtin_src = "export intrinsic struct Weak<T> {\n\
    public function new(v: T) -> Weak<T>;\n\
    public function upgrade(self) -> ?T;\n\
}\n\
export intrinsic struct StackTrace {\n\
    public function capture() -> StackTrace;\n\
    public function len(self) -> i32;\n\
}\n\
intrinsic function reflect_value_ty(v: opaque) -> u32;\n\
export function pure_value_ty(v: opaque) -> u32 { return reflect_value_ty(v); }\n\
intrinsic function reflect_value_kind(v: opaque) -> i32;\n\
export function pure_value_kind(v: opaque) -> i32 { return reflect_value_kind(v); }\n\
intrinsic function reflect_value_is_nil(v: opaque) -> bool;\n\
export function pure_value_is_nil(v: opaque) -> bool { return reflect_value_is_nil(v); }\n\
intrinsic function reflect_value_set_field(v: opaque, i: i32, x: opaque) -> bool;\n\
export function pure_value_set_field(v: opaque, i: i32, x: opaque) -> bool { return reflect_value_set_field(v, i, x); }\n\
intrinsic function reflect_type_kind(t: u32) -> i32;\n\
export function pure_type_kind(t: u32) -> i32 { return reflect_type_kind(t); }\n\
intrinsic function reflect_type_field_count(t: u32) -> i32;\n\
export function pure_type_field_count(t: u32) -> i32 { return reflect_type_field_count(t); }\n\
intrinsic function reflect_type_field_visible(t: u32, i: i32) -> bool;\n\
export function pure_type_field_visible(t: u32, i: i32) -> bool { return reflect_type_field_visible(t, i); }\n\
intrinsic function reflect_type_member_count(t: u32) -> i32;\n\
export function pure_type_member_count(t: u32) -> i32 { return reflect_type_member_count(t); }\n";
    let app_src = "import { Weak, StackTrace, pure_value_ty, pure_value_kind, pure_value_is_nil, pure_value_set_field, pure_type_kind, pure_type_field_count, pure_type_field_visible, pure_type_member_count } from \"builtin\";\n\
function upgrade_only(w: Weak<str>) -> ?str {\n\
    return w.upgrade();\n\
}\n\
function trace_len_only(t: StackTrace) -> i32 {\n\
    return t.len();\n\
}\n\
function pure_reflect(v: opaque, t: u32) -> i32 {\n\
    pure_value_ty(v);\n\
    pure_value_kind(v);\n\
    pure_value_is_nil(v);\n\
    pure_value_set_field(v, 0, v);\n\
    pure_type_kind(t);\n\
    pure_type_field_count(t);\n\
    pure_type_field_visible(t, 0);\n\
    pure_type_member_count(t);\n\
    return 0;\n\
}\n";
    let module = emitted_module_with_builtin(builtin_src, app_src, "builtin pure exports");
    let (names, bodies) = parse_bodies(&module);

    let upgrade = bodies
        .iter()
        .find(|b| b.calls(&names).contains(&"rut_runtime_weak_upgrade"))
        .expect("weak upgrade body");
    assert_pure_runtime_call(upgrade, &names, "rut_runtime_weak_upgrade");
    assert_eq!(
        upgrade.fault_pending, 1,
        "only the optional box allocation in weak_upgrade may branch"
    );

    let trace_len = bodies
        .iter()
        .find(|b| b.calls(&names).contains(&"rut_runtime_stack_trace_len"))
        .expect("stack trace len body");
    assert_pure_runtime_call(trace_len, &names, "rut_runtime_stack_trace_len");
    assert_eq!(
        trace_len.site_sets, 1,
        "pure stack_trace_len must have only the entry fuel-tick guard"
    );
    assert_eq!(
        trace_len.fault_pending, 0,
        "pure stack_trace_len must have no fault branch"
    );

    for pure in [
        "rut_runtime_reflect_value_ty",
        "rut_runtime_reflect_value_kind",
        "rut_runtime_reflect_value_is_nil",
        "rut_runtime_reflect_value_set_field",
        "rut_runtime_reflect_type_kind",
        "rut_runtime_reflect_type_field_count",
        "rut_runtime_reflect_type_field_visible",
        "rut_runtime_reflect_type_member_count",
    ] {
        let reflect = bodies
            .iter()
            .find(|b| b.calls(&names).contains(&pure))
            .unwrap_or_else(|| panic!("no body for {pure}"));
        assert_pure_runtime_call(reflect, &names, pure);
        assert_eq!(
            reflect.site_sets, 1,
            "{pure} must have only the entry fuel-tick guard"
        );
        assert_eq!(reflect.fault_pending, 0, "{pure} must have no fault branch");
    }
}

#[test]
fn capture_prologue_allocations_carry_a_nonzero_source_site() {
    let src = "function capture_local() -> i32 {\n\
    let x = 7;\n\
    let f = function() -> i32 { return x; };\n\
    return f();\n\
}\n\
function capture_param(x: i32) -> i32 {\n\
    let f = function() -> i32 { return x; };\n\
    return f();\n\
}\n";
    let module = emitted_module(src, "capture prologue");
    let static_bytes = static_image(&module);
    let sites = trace_sites(&static_bytes);
    let (names, bodies) = parse_bodies(&module);
    let mut checked = 0;
    for body in &bodies {
        let value_news = call_positions(body, &names, "rut_runtime_value_new");
        if value_news.is_empty() {
            continue;
        }
        let first_alloc = value_news[0];
        let first_guard = body
            .ops
            .iter()
            .enumerate()
            .find_map(|(i, op)| match *op {
                Op::Call(idx)
                    if names.get(idx as usize).map(String::as_str)
                        == Some("rut_runtime_site_set") =>
                {
                    Some(i)
                }
                _ => None,
            })
            .expect("a guard site precedes fallible allocation");
        assert!(
            first_guard < first_alloc,
            "prologue allocation at op {first_alloc} has no preceding GuardSite"
        );
        let triple = body
            .guard_triples
            .iter()
            .copied()
            .find(|&(start, end, meta)| start != 0 && end != 0 && meta > 0)
            .expect("a nonzero prologue guard triple");
        let site = sites
            .iter()
            .find(|s| s.call_site == triple.2 as u32)
            .unwrap_or_else(|| panic!("no trace site for prologue guard {triple:?}"));
        assert!(
            site.line > 0 && site.col > 0,
            "prologue guard site must name a source position: {site:?}"
        );
        checked += 1;
    }
    assert!(
        checked > 0,
        "fixture must lower capture prologue allocations"
    );
}

#[test]
fn nil_deref_guard_carries_the_operation_span_and_trace_position() {
    let src = "offer function main() -> i32 {\n    let x: ?i32 = nil;\n    let y = x!;\n    return y;\n}\n";
    let module = emitted_module(src, "nil deref fixture");
    let static_bytes = static_image(&module);
    let sites = trace_sites(&static_bytes);
    let (names, bodies) = parse_bodies(&module);

    // The deref operation `x!` spans bytes 66..68 on line 3, column 13.
    let body = bodies
        .iter()
        .find(|b| {
            b.guard_triples
                .iter()
                .any(|&(start, end, _)| start == 66 && end == 68)
        })
        .unwrap_or_else(|| {
            panic!(
                "no GuardSite with the deref span 66..68; bodies: {:?}",
                bodies.iter().map(|b| &b.guard_triples).collect::<Vec<_>>()
            )
        });
    let triple = body
        .guard_triples
        .iter()
        .copied()
        .find(|&(start, end, _)| start == 66 && end == 68)
        .unwrap();
    let trace_meta = triple.2;
    assert!(trace_meta > 0, "the deref guard carries a trace meta id");
    let site = sites
        .iter()
        .find(|s| s.call_site == trace_meta as u32)
        .unwrap_or_else(|| panic!("no trace site descriptor for meta {trace_meta}: {sites:?}"));
    assert_eq!((site.line, site.col), (3, 13));

    // Ordering: the deref GuardSite's trace-site tail is followed directly
    // by the nil-deref fault branch (`fault_new`), with no intervening call.
    let pos = guard_site_set_pos(body, &names, 66, 68).expect("deref guard site_set call");
    let trace_site_idx = names
        .iter()
        .position(|n| n == "rut_runtime_trace_site")
        .unwrap() as u32;
    assert_eq!(body.ops[pos + 1], Op::I32Const(trace_meta));
    assert_eq!(body.ops[pos + 2], Op::Call(trace_site_idx));
    let (_, next) = next_call(body, pos + 3).expect("deref fault_new call");
    assert_eq!(
        names.get(next as usize).map(String::as_str),
        Some("rut_runtime_fault_new"),
        "the deref guard must immediately precede the faulting op"
    );

    // No expression restoration writes an empty guard site after the operation.
    assert!(
        !body
            .guard_triples
            .iter()
            .any(|&(start, end, _)| start == 0 && end == 0),
        "restore-style empty GuardSite emitted: {:?}",
        body.guard_triples
    );
}

#[test]
fn invalid_from_code_guard_and_check_fault_carry_the_call_position() {
    let src = "function decode() -> i32 {\n    let s = str::from_code(0xD800u32);\n    return s.len();\n}\n";
    let module = emitted_module(src, "from_code fixture");
    let static_bytes = static_image(&module);
    let sites = trace_sites(&static_bytes);
    let (names, bodies) = parse_bodies(&module);

    let call_start = src.find("str::from_code").expect("call start") as i32;
    let call_end = src[call_start as usize..]
        .find(')')
        .map(|d| call_start + d as i32 + 1)
        .expect("call end");
    let body = bodies
        .iter()
        .find(|b| {
            b.guard_triples
                .iter()
                .any(|&(start, end, _)| start == call_start && end == call_end)
        })
        .unwrap_or_else(|| {
            panic!(
                "no GuardSite for from_code call span {call_start}..{call_end}; bodies: {:?}",
                bodies
                    .iter()
                    .map(|b| (&b.guard_triples, b.calls(&names)))
                    .collect::<Vec<_>>()
            )
        });
    let triple = body
        .guard_triples
        .iter()
        .copied()
        .find(|&(start, end, _)| start == call_start && end == call_end)
        .unwrap();
    let trace_meta = triple.2;
    let site = sites
        .iter()
        .find(|s| s.call_site == trace_meta as u32)
        .unwrap_or_else(|| panic!("no trace site descriptor for meta {trace_meta}: {sites:?}"));
    assert_eq!((site.line, site.col), (2, 13));

    let pos = guard_site_set_pos(body, &names, call_start, call_end)
        .expect("from_code guard site_set call");
    let trace_site_idx = names
        .iter()
        .position(|n| n == "rut_runtime_trace_site")
        .unwrap() as u32;
    assert_eq!(body.ops[pos + 2], Op::Call(trace_site_idx));
    let (from_code_pos, from_code_idx) = next_call(body, pos + 3).expect("from_code runtime call");
    assert_eq!(
        names.get(from_code_idx as usize).map(String::as_str),
        Some("rut_runtime_value_str_from_code")
    );
    // Pure release/store work may sit between the call and check_fault; the
    // next fault machinery call must be check_fault's fault_pending.
    let (check_pos, _) = body
        .ops
        .iter()
        .enumerate()
        .skip(from_code_pos + 1)
        .find_map(|(i, op)| match *op {
            Op::Call(idx)
                if names.get(idx as usize).map(String::as_str)
                    == Some("rut_runtime_fault_pending") =>
            {
                Some((i, idx))
            }
            _ => None,
        })
        .expect("from_code must emit check_fault right after its runtime call");
    let intervening_guard = body.ops[from_code_pos + 1..check_pos]
        .iter()
        .any(|op| match *op {
            Op::Call(idx) => matches!(
                names.get(idx as usize).map(String::as_str),
                Some("rut_runtime_site_set") | Some("rut_runtime_trace_site")
            ),
            _ => false,
        });
    assert!(
        !intervening_guard,
        "guard or trace update intervened between from_code and check_fault"
    );
}
