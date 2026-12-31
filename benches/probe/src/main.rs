//! rut-bench-probe — the in-process half of `benches/` (see
//! `benches/README.md`).
//!
//! Output is a single JSON object on stdout with the same shape as before:
//! `{"workload","checksum","iters","compile_ms","exec_ms":[...],
//!   "exec_min_ms","exec_median_ms","fuel","heap_peak_bytes","trapped"}`.

use rut_host::HostEngine;
use std::time::Instant;

const INK_ZIP: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/ink.zip"));
const JSON_ZIP: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/json.zip"));

struct Args {
    workload: String,
    iters: usize,
    fuel: Option<u64>,
    heap_bytes: Option<u64>,
}

fn usage() -> ! {
    eprintln!(
        "usage: rut-bench-probe --workload <file.rut | module-dir> [--iters N] \
         [--fuel N] [--heap-bytes N]"
    );
    std::process::exit(2);
}

fn parse_args() -> Args {
    let argv: Vec<String> = std::env::args().collect();
    let mut workload: Option<String> = None;
    let mut iters: usize = 5;
    let mut fuel: Option<u64> = None;
    let mut heap_bytes: Option<u64> = Some(1024 * 1024 * 1024);
    let mut i = 1;
    while i < argv.len() {
        let take = |i: &mut usize| -> String {
            *i += 1;
            match argv.get(*i) {
                Some(v) => v.clone(),
                None => usage(),
            }
        };
        match argv[i].as_str() {
            "--workload" => workload = Some(take(&mut i)),
            "--iters" => iters = take(&mut i).parse().unwrap_or_else(|_| usage()),
            "--fuel" => fuel = Some(take(&mut i).parse().unwrap_or_else(|_| usage())),
            "--heap-bytes" => heap_bytes = Some(take(&mut i).parse().unwrap_or_else(|_| usage())),
            "-h" | "--help" => usage(),
            other => {
                eprintln!("unknown argument: {other}");
                usage();
            }
        }
        i += 1;
    }
    Args {
        workload: workload.unwrap_or_else(|| usage()),
        iters: iters.max(1),
        fuel,
        heap_bytes,
    }
}

fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

fn median(mut xs: Vec<f64>) -> f64 {
    if xs.is_empty() {
        return 0.0;
    }
    xs.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let n = xs.len();
    if n % 2 == 1 {
        xs[n / 2]
    } else {
        (xs[n / 2 - 1] + xs[n / 2]) / 2.0
    }
}

fn fail(msg: impl std::fmt::Display) -> ! {
    eprintln!("rut-bench-probe: {msg}");
    std::process::exit(1);
}

fn mount_zip(
    program: rut_driver::BundleBuilder,
    zip: &[u8],
    name: &str,
) -> rut_driver::BundleBuilder {
    let mounted =
        rut_driver::Bundle::parse(zip).unwrap_or_else(|e| fail(format!("mount {name}: {e}")));
    let mut program = program;
    for p in mounted.pkgs() {
        program = program.pkg(p.clone());
    }
    program
}

fn compile_program(program: rut_driver::Bundle) -> rut_driver::CompiledRun {
    let compiled = rut_driver::Session::builder()
        .bundle(program)
        .build()
        .compile()
        .unwrap_or_else(|e| fail(format!("compile: {e}")));
    if !compiled.diags().is_empty() {
        eprint!("{}", compiled.render_diags());
        fail("compile failed");
    }
    compiled
}

fn main() {
    let args = parse_args();
    let path = std::path::Path::new(&args.workload);

    let t0 = Instant::now();
    let compiled = if path.is_dir() {
        let loaded = rut_native::dir_pkgs(path)
            .unwrap_or_else(|e| fail(format!("load {}: {e}", path.display())));
        let mut program = rut_driver::Bundle::builder()
            .root(loaded.root_spec().expect("a parsed archive names its root"));
        for p in loaded.pkgs() {
            program = program.pkg(p.clone());
        }
        compile_program(program.build())
    } else {
        let src = std::fs::read_to_string(path)
            .unwrap_or_else(|e| fail(format!("cannot read {}: {e}", path.display())));
        let program = mount_zip(
            mount_zip(rut_driver::Bundle::builder(), INK_ZIP, "ink"),
            JSON_ZIP,
            "json",
        )
        .pkg(
            rut_driver::Pkg::builder("bench", &src)
                .manifest(rut_driver::Manifest::lib("bench", &["ink", "json"]))
                .build(),
        )
        .root("bench")
        .build();
        compile_program(program)
    };
    let compile_ms = t0.elapsed().as_secs_f64() * 1e3;

    let targets = compiled.provider_targets().to_vec();
    let mut policy = rut_host::ProviderPolicy::new();
    for t in &targets {
        if t.kind == rut_driver::ProviderKind::Native {
            let _ = policy.allow_native(&t.package_name, t.package_hash, t.artifact_sha256);
        }
    }
    let input = compiled
        .into_engine_input()
        .unwrap_or_else(|e| fail(format!("engine input: {e}")));
    let limits = rut_host::Limits {
        fuel: args.fuel.unwrap_or(0),
        cancel_fuel: 1_000_000,
        heap_limit_bytes: args.heap_bytes,
    };

    let mut exec_ms: Vec<f64> = Vec::with_capacity(args.iters);
    let mut fuel: u64 = 0;
    let mut heap_peak_bytes: u64 = 0;
    let mut trapped: Option<String> = None;
    let mut logs: Vec<String> = Vec::new();
    for _ in 0..args.iters {
        let mut engine = rut_wasmtime::Engine::builder(input.clone())
            .provider_policy(policy.clone())
            .limits(limits)
            .build()
            .unwrap_or_else(|e| fail(format!("boot: {}", e.message)));
        let t = Instant::now();
        let res = engine.call_offer::<_, ()>("main", ());
        let _ = engine.drive(rut_host::Wait::Block);
        exec_ms.push(t.elapsed().as_secs_f64() * 1e3);
        logs.extend(engine.take_output_lines());
        fuel = fuel.max(engine.fuel_used());
        heap_peak_bytes = heap_peak_bytes.max(engine.heap_used());
        if let Err(trap) = res {
            trapped = Some(format!("{:?}: {}", trap.kind, trap.message));
            break;
        }
    }

    let checksum = logs.iter().rev().find_map(|line| {
        line.split_once("CHECKSUM ")
            .map(|(_, v)| v.trim().to_string())
    });

    let min = exec_ms.iter().cloned().fold(f64::INFINITY, f64::min);
    let json = format!(
        "{{\"workload\":\"{}\",\"checksum\":{},\"iters\":{},\"compile_ms\":{:.4},\
         \"exec_ms\":[{}],\"exec_min_ms\":{:.4},\"exec_median_ms\":{:.4},\
         \"fuel\":{},\"heap_peak_bytes\":{},\"trapped\":{}}}",
        json_escape(&args.workload),
        match &checksum {
            Some(c) => format!("\"{}\"", json_escape(c)),
            None => "null".to_string(),
        },
        exec_ms.len(),
        compile_ms,
        exec_ms
            .iter()
            .map(|v| format!("{v:.4}"))
            .collect::<Vec<_>>()
            .join(","),
        if min.is_finite() { min } else { 0.0 },
        median(exec_ms.clone()),
        fuel,
        heap_peak_bytes,
        match &trapped {
            Some(t) => format!("\"{}\"", json_escape(t)),
            None => "null".to_string(),
        }
    );
    println!("{json}");
    if trapped.is_some() {
        std::process::exit(1);
    }
}
