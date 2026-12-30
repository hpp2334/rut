//! Trace-site table law: sites are unique by `(fn_id, line, col)`,
//! descriptors carry four full 32-bit fields, and table growth stays
//! linear with distinct source positions (including past the old u16 cap).

use std::collections::HashSet;

use rut_abi::layout::STATIC_BASE;
use rut_abi::static_data::{
    header_offset, trace_site_offset, STATIC_DATA_MAGIC, STATIC_DATA_VERSION, TRACE_SITE_DESC_BYTES,
};
use rut_compiler::{Compilation, Compiler, Emitted, Manifest, ModuleSource, Spec, StagedPkg};
use wasmparser::{DataKind, Operator, Parser, Payload};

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

fn emit(out: &Compilation, what: &str) -> Emitted {
    assert!(
        out.diags().is_empty(),
        "{what} diagnostics: {:?}",
        out.diags().iter().map(|d| &d.msg).collect::<Vec<_>>()
    );
    out.emit_wasm()
        .unwrap_or_else(|e| panic!("{what} emits: {e}"))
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct Site {
    line: u32,
    col: u32,
    fn_id: u32,
    call_site: u32,
}

fn trace_sites(static_bytes: &[u8]) -> Vec<Site> {
    let count = u32_at(static_bytes, header_offset::TRACE_SITE_COUNT) as usize;
    let off = u32_at(static_bytes, header_offset::TRACE_SITES_OFF);
    if count == 0 {
        return Vec::new();
    }
    let base = (off - STATIC_BASE) as usize;
    (0..count)
        .map(|i| {
            let at = base + i * TRACE_SITE_DESC_BYTES;
            Site {
                line: u32_at(static_bytes, at + trace_site_offset::LINE),
                col: u32_at(static_bytes, at + trace_site_offset::COL),
                fn_id: u32_at(static_bytes, at + trace_site_offset::FN_ID),
                call_site: u32_at(static_bytes, at + trace_site_offset::CALL_SITE),
            }
        })
        .collect()
}

fn site_count(emitted: &Emitted) -> usize {
    trace_sites(&static_image(&emitted.module)).len()
}

/// `offer function main() -> i32` returning a left-associative sum of `n`
/// ones; every nested binary node starts at the same `(line, col)`, so
/// dedup collapses the run to one site per distinct position.
fn same_position_source(n: usize) -> String {
    let sum = std::iter::repeat_n("1", n).collect::<Vec<_>>().join(" + ");
    format!("offer function main() -> i32 {{\n    return {sum};\n}}\n")
}

/// `n` call statements, each on its own source line (distinct positions).
fn calls_source(n: usize) -> String {
    let mut src = String::from(
        "function touch() -> i32 {\n    let a = 1;\n    let b = 2;\n    return a + b;\n}\n\
         offer function main() -> i32 {\n",
    );
    for _ in 0..n {
        src.push_str("    touch();\n");
    }
    src.push_str("    return 0;\n}\n");
    src
}

/// `bodies * per_body` call statements spread across small exported
/// functions so each body stays far below wasm's per-function local cap
/// while the whole package still produces >u16::MAX distinct trace sites.
fn many_body_calls_source(bodies: usize, per_body: usize) -> String {
    let mut src = String::from("function touch() -> i32 {\n    return 1;\n}\n");
    for b in 0..bodies {
        src.push_str(&format!("export function w{b}() -> i32 {{\n"));
        for _ in 0..per_body {
            src.push_str("touch();\n");
        }
        src.push_str("return 0;\n}\n");
    }
    src
}

#[test]
fn repeated_same_position_nodes_do_not_add_sites() {
    let small = emit(&compile(&same_position_source(8)), "8-term sum");
    let large = emit(&compile(&same_position_source(48)), "48-term sum");
    let small_sites = trace_sites(&static_image(&small.module));
    let large_sites = trace_sites(&static_image(&large.module));
    assert!(!small_sites.is_empty(), "the fixture emits trace sites");
    assert!(
        large_sites.len() <= small_sites.len() + 1 && large_sites.len() <= 4,
        "48 same-position binary nodes added sites: small={} large={} ({large_sites:?})",
        small_sites.len(),
        large_sites.len()
    );
    let unique: HashSet<(u32, u32, u32)> = large_sites
        .iter()
        .map(|s| (s.fn_id, s.line, s.col))
        .collect();
    assert_eq!(
        unique.len(),
        large_sites.len(),
        "trace sites are unique by (fn_id, line, col)"
    );
    for (i, s) in large_sites.iter().enumerate() {
        assert_eq!(
            s.call_site,
            (i + 1) as u32,
            "descriptor index {i} carries its 1-based call-site id"
        );
    }
}

#[test]
fn trace_site_growth_is_linear() {
    let empty = emit(
        &compile("offer function main() -> i32 { return 0; }\n"),
        "empty",
    );
    let hundred = emit(&compile(&calls_source(100)), "100 calls");
    let two_hundred = emit(&compile(&calls_source(200)), "200 calls");
    let c0 = site_count(&empty);
    let c100 = site_count(&hundred);
    let c200 = site_count(&two_hundred);
    assert!(
        c100 > c0 && c200 > c100,
        "distinct call positions add sites: {c0} -> {c100} -> {c200}"
    );
    assert!(
        c200 <= 2 * c100 + 8,
        "site growth is not linear: {c0} -> {c100} -> {c200}"
    );
    let d100 = hundred.static_end.saturating_sub(empty.static_end);
    let d200 = two_hundred.static_end.saturating_sub(empty.static_end);
    assert!(
        d200 <= 2 * d100 + 256,
        "static_end growth is not linear: {d100} -> {d200}"
    );
    let m100 = hundred.module.len().saturating_sub(empty.module.len());
    let m200 = two_hundred.module.len().saturating_sub(empty.module.len());
    assert!(
        m200 <= 2 * m100 + 4096,
        "module growth is not linear: {m100} -> {m200}"
    );
}

/// Past 65,535 sites the 32-bit `call_site_id` field must keep full
/// values and emission must not silently truncate or refuse.
#[test]
fn trace_site_ids_survive_past_u16_max() {
    let emitted = emit(
        &compile(&many_body_calls_source(128, 515)),
        ">u16 trace sites",
    );
    let sites = trace_sites(&static_image(&emitted.module));
    assert!(
        sites.len() > u16::MAX as usize,
        "expected > u16::MAX trace sites, got {}",
        sites.len()
    );
    let last = sites.last().expect("trace sites");
    let last_index = (sites.len() - 1) as u32;
    assert_eq!(last.call_site, last_index + 1);
    assert!(
        last.call_site > u16::MAX as u32,
        "call_site_id stays full 32-bit: {}",
        last.call_site
    );
    let wide = sites
        .iter()
        .find(|s| s.call_site > u16::MAX as u32)
        .expect("a descriptor past the u16 range");
    assert_eq!(wide.call_site, wide_index(&sites, wide) + 1);
    let unique: HashSet<(u32, u32, u32)> = sites.iter().map(|s| (s.fn_id, s.line, s.col)).collect();
    assert_eq!(unique.len(), sites.len());
}

fn wide_index(sites: &[Site], wanted: &Site) -> u32 {
    sites
        .iter()
        .position(|s| s == wanted)
        .expect("site in table") as u32
}
