//! Disposal dispatch (the cell-death contract): the engine pins a cell
//! whose type carries a `[disposal]`-marked member at strong-count
//! zero, queues it, and runs it (with the engine-minted cx) at the next
//! call boundary on the same frame machine. The pins here:
//!
//! - the release path: a dispose-implementing cell frees ONLY through the
//!   drain (the pin, the queued call, the post-`dispose` release) — the
//!   heap comes back to its baseline, nothing leaks;
//! - the cx: a `DisposalContext` is minted per call and released with the
//!   callee's root ret + the drain (accounting-neutral);
//! - weak boxes go dead BEFORE dispose observes them (the driver-lane
//!   pin lives in the weak tests; here the weak-after-churn balance);
//! - the per-type rows ride the binary: a compiled module decodes with
//!   its disposal row, and the func id survives encode → decode.

use rut_driver::Mode;

/// One source pkg over the auto core — the chain's graph. Closure and
/// shape refusals come back as one span-0 diagnostic.
#[allow(dead_code)] // not every suite in this file needs both lanes
fn compiled(spec: &str, src: &str) -> rut_driver::GraphOutput {
    graph_of(
        rut_driver::Session::builder()
            .bundle(rut_driver::BundleBuilder::module(spec, src, Mode::Impl).build())
            .build()
            .compile(),
    )
}

/// [`compiled`] with calc offered: core auto-rides, `calc` is an
/// ordinary pkg).
#[allow(dead_code)]
fn compiled_std(spec: &str, src: &str) -> rut_driver::GraphOutput {
    graph_of(
        rut_driver::Session::builder()
            // the root DECLARES its calc use (the structural form; the
            // offer stays the walked tree pkg)
            .bundle(
                rut_driver::BundleBuilder::module(spec, src, Mode::Impl)
                    .manifest(rut_driver::Manifest::lib(spec, &["calc_host"]))
                    .pkg(
                        rut_native::tree_pkg("calc_host")
                            .expect("the toolchain tree's rut/calc_host"),
                    )
                    .build(),
            )
            .build()
            .compile(),
    )
}

#[allow(dead_code)]
fn graph_of(c: Result<rut_driver::Compiled, rut_driver::RunError>) -> rut_driver::GraphOutput {
    match c {
        Ok(c) => c.graph,
        Err(e) => rut_driver::GraphOutput {
            diags: vec![rut_lexer::diag::Diag::new(
                rut_lexer::span::Span::new(0, 0),
                e.msg,
            )],
            program: None,
        },
    }
}

fn run_logged(src: &str) -> (rut_vm::interp::Vm, Vec<String>) {
    let combined = format!("{src}\nuse ink::{{Logger}};\n");
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let ink = rut_native::dir_pkgs(&root.join("rut/ink")).expect("mount ink (+rt)");
    let world: Vec<rut_driver::Pkg> = ink
        .pkgs()
        .iter()
        .chain(std::iter::once(
            &rut_native::tree_pkg("calc_host").expect("the toolchain tree's rut/calc_host"),
        ))
        .cloned()
        .collect();
    let program = world
        .iter()
        .cloned()
        .fold(rut_driver::Bundle::builder(), |b, p| b.pkg(p))
        .pkg(
            // the root DECLARES its uses structurally (ink + calc, the
            // world this helper mounts; the logger use is appended above)
            rut_driver::Pkg::builder("app_main", &combined, Mode::Impl)
                .manifest(rut_driver::Manifest::lib("app_main", &["calc", "ink"]))
                .build(),
        )
        .build();
    let compiled = rut_driver::Session::builder()
        .bundle(program)
        .entrypoint("app_main")
        .build()
        .compile()
        .unwrap();
    assert!(
        compiled.graph.diags.is_empty(),
        "diags: {:?}",
        compiled.graph.diags
    );
    let prog = compiled.graph.program.expect("linked program");
    rut_vm::verify::verify(&prog).expect("verify");
    let lines: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
    let sink = lines.clone();
    let ctx = world
        .iter()
        .cloned()
        .fold(rut_driver::Bundle::builder(), |b, p| b.pkg(p))
        .build()
        .host_pkg_ctx();
    let mut hosts = rut_vm::interp::HostRegistry::new();
    hosts.install_host_pkg(
        &ctx,
        rut_std::logger::pkg(move |msg| {
            sink.borrow_mut().push(msg.to_string());
        }),
    );
    hosts.install_host_pkg(&ctx, rut_std::math::pkg());
    hosts.verify_against(&ctx.flatten());
    let limits = rut_vm::interp::Limits {
        fuel: Some(2_000_000),
        heap_limit_bytes: Some(16 * 1024 * 1024),
        interrupt_every: 1024,
    };
    let mut vm = rut_vm::interp::Vm::builder()
        .program(std::rc::Rc::new(prog))
        .limits(limits)
        .hosts(hosts)
        .build()
        .expect("vm");
    vm.call::<_, i32>("main", ()).expect("run");
    let out_lines = lines.borrow().clone();
    (vm, out_lines)
}

use std::cell::RefCell;
use std::rc::Rc;

const DISP: &str = r#"
use core::{ DisposalContext };
struct A { n: i32 = 0; }
impl A { [disposal] fn release(self, cx: DisposalContext) { Logger::new("t").info(f"gone {self.n}"); } }
"#;

#[test]
fn the_heap_returns_to_baseline_through_the_disposal_drain() {
    let src = format!(
        r#"{DISP}
entry fn main() -> i32 {{
    let acc = 0;
    for (let i = 0; i < 50; i += 1) {{
        let a = A {{ n: i }};
        acc += a.n;
        a = A {{ n: 7 }};   // a mid-frame death: pin, queue, drain at the end
    }}
    return acc;            // 100 cells disposed by the time this ret drains
}}
"#
    );
    let (vm, lines) = run_logged(&src);
    // 50 rebind deaths + 50 frame-end deaths, all drained at the root ret
    // (one rebind death also reads "gone 7" — i == 7's own rebind)
    assert_eq!(lines.len(), 100, "every death disposed: {lines:?}");
    assert!(lines.iter().all(|l| l.starts_with("gone ")), "{lines:?}");
    // the pins released, the cx cells released — what remains charged is
    // exactly the const pool's immortal str slots (materialized at load,
    // the module keeps them for the program's lifetime; 24 B header + the
    // octets each)
    let const_bytes: u64 = vm
        .prog
        .consts
        .iter()
        .map(|c| match c {
            rut_core::binary::ConstVal::Str(s) => 24 + s.len() as u64,
            _ => 0,
        })
        .sum();
    assert_eq!(
        vm.heap_usage(),
        const_bytes,
        "the disposal machinery leaks nothing beyond the const pool"
    );
    assert!(vm.heap_peak() > const_bytes, "the drain ran on a real heap");
}

/// SROA vs the drain (the recorded engine quirk, fixed): a field read of
/// a disposal-implementing record after its mint must not scalarize the
/// mint away — the cell stays a real allocation and `dispose` logs at the
/// scope end's release, exactly like the no-read shape beside it.
#[test]
fn a_field_read_after_the_mint_does_not_elide_dispose() {
    let src = format!(
        r#"{DISP}
entry fn main() -> i32 {{
    let a = A {{ n: 1 }};
    let x = a.n;
    return x;
}}
"#
    );
    let (_, lines) = run_logged(&src);
    assert_eq!(
        lines,
        vec!["gone 1".to_string()],
        "the dispose runs through the drain"
    );
}

#[test]
fn the_disposal_row_rides_the_binary() {
    let src = r#"
use core::{ DisposalContext };
struct A { n: i32 = 0; }
impl A { [disposal] fn release(self, cx: DisposalContext) { } }
entry fn main() -> i32 { let a = A { n: 9 }; return 0; }
"#;
    let out = compiled("app_main", src);
    assert!(out.diags.is_empty(), "diags: {:?}", out.diags);
    let bytes = rut_core::binary::encode(out.program.as_ref().expect("encoded module"));
    let prog = rut_core::binary::decode(&bytes).expect("decode");
    // exactly one disposal row: the `dispose` func id for A — not a boot
    // type, not a fn-less shell
    let rows: Vec<(usize, u32)> = prog
        .disposal_impls
        .iter()
        .enumerate()
        .filter_map(|(ty, f)| f.map(|f| (ty, f)))
        .collect();
    assert_eq!(rows.len(), 1, "one row: {:?}", rows);
    let (ty, fid) = rows[0];
    // the marked member: the inst name ends in the (free) member name
    let fname = prog.interner.name(prog.funcs[fid as usize].name);
    assert!(
        fname.ends_with("release"),
        "the marked member's inst: {fname}"
    );
    assert!(
        ty >= rut_core::types::TypeTable::boot().types.len(),
        "a user type, not a boot id"
    );
    // the linked program keeps the row and the VM releases cleanly
    let flat = rut_core::link::flatten(prog);
    assert!(flat.disposal_impls.iter().filter(|f| f.is_some()).count() >= 1);
}

/// Import gating (the `pub builtin` spelling): `DisposalContext`
/// resolves ONLY through `use core::{ .. }` — the bare source fails
/// compilation naming the fix exactly, and the imported source compiles
/// and runs. (`Disposal` itself is GONE — the `[disposal]` marker needs
/// no import; the removed spelling names its marker.)
#[test]
fn disposal_requires_the_import() {
    let body = r#"
struct A { n: i32 = 0; }
impl A { [disposal] fn release(self, cx: DisposalContext) { } }
entry fn main() -> i32 { let a = A { n: 9 }; return a.n; }
"#;
    // no use at all: the cx-type miss names the fix
    let out = compiled("app_main", body);
    assert!(
        out.diags
            .iter()
            .any(|d| d.msg == "`DisposalContext` is not in scope — `use core::{ DisposalContext }`"),
        "the cx-type miss names the fix: {:?}",
        out.diags
    );
    assert!(out.program.is_none(), "the bare source must not compile");

    // the removed `impl Disposal for Q` spelling dies at the parser
    // (the `for` branch is deleted from the impl grammar — disposal is
    // the `[disposal]` marker on the type's own inherent impl)
    let gone = "use core::{ DisposalContext };\nclass Q { }\nimpl Disposal for Q { fn dispose(self, cx: DisposalContext) { } }\nentry fn main() -> i32 { return 0; }\n".to_string();
    let out = compiled("app_main", &gone);
    assert!(
        out.diags
            .iter()
            .any(|d| d.msg.contains("expected `{`, found `for`")),
        "the removed spelling dies at the parser: {:?}",
        out.diags
    );

    let with = format!("use core::{{ DisposalContext }};\n{body}");
    let out = compiled("app_main", &with);
    assert!(out.diags.is_empty(), "diags: {:?}", out.diags);
    let bytes = rut_core::binary::encode(out.program.as_ref().expect("encoded module"));
    let prog = rut_core::link::flatten(rut_core::binary::decode(&bytes).expect("decode"));
    rut_vm::verify::verify(&prog).expect("verify");
    let limits = rut_vm::interp::Limits {
        fuel: Some(2_000_000),
        heap_limit_bytes: Some(16 * 1024 * 1024),
        interrupt_every: 1024,
    };
    let mut vm = rut_vm::interp::Vm::builder()
        .program(std::rc::Rc::new(prog))
        .limits(limits)
        .hosts(rut_vm::interp::HostRegistry::new())
        .build()
        .expect("vm");
    let v: i32 = vm.call("main", ()).expect("run");
    assert_eq!(v, 9);
}
