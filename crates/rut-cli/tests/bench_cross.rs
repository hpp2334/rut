//! The `bench_cross` benchmark pkg (the crossing-fastpath plan, phase
//! 0): the two nops crossing end to end the way the bench row drives
//! them — rut code calls the host rows, the host answers, the result
//! feeds a rut accumulator. The bodies are the identity / a four-way
//! sum, so an equality check against the inline rut twins also proves
//! the crossing preserves bits exactly (including negatives).
//!
//! Covered per the phase: both surfaces (the committed
//! `bench_cross` pkg — its crate's zip — and this fixture mirror)
//! declare the SAME contract and both compile against the one binding
//! set; the host answers round-trip; the inline twins agree with the
//! host on a sweep of values (the checksum law the bench row relies
//! on).

use std::rc::Rc;

use rut_vm::interp::Vm;

const FIXTURE_DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/bench-cross");

const SRC: &str = r#"
import { nop, nop4 } from "bench_cross";

// loop B's twins in the bench row: the SAME body shape as the host
// nops, so A-B isolates the crossing, not the work
function nop_rut(x: i64) -> i64 {
    return x;
}

function nop4_rut(a: i64, b: i64, c: i64, d: i64) -> i64 {
    return a + b + c + d;
}

offer function host_nop(x: i64) -> i64 { return nop(x); }

offer function host_nop4(a: i64, b: i64, c: i64, d: i64) -> i64 { return nop4(a, b, c, d); }

// a sweep the test asserts at zero: the host crossing and the inline
// twin must agree bit-for-bit on every value (the bench row's checksum
// law — host loop and rut loop accumulate the same sums)
offer function twins_agree(n: i64) -> i64 {
    let fails: i64 = 0;
    let i: i64 = 0;
    while (i < n) {
        let x = i * 7919 - 1000003;
        if (nop(x) != nop_rut(x)) { fails += 1; }
        if (nop4(x, x + 1, x + 2, x + 3) != nop4_rut(x, x + 1, x + 2, x + 3)) { fails += 10; }
        i += 1;
    }
    return fails;
}
"#;

/// The fixture mirror, walked (a real package directory on disk).
fn fixture_surface() -> rut_driver::Bundle {
    rut_native::dir_pkgs(std::path::Path::new(FIXTURE_DIR)).expect("mount bench_cross")
}

/// The committed pkg, through its crate's zip.
fn committed_surface() -> rut_driver::Bundle {
    rut_bench_cross::pkg()
        .bundle()
        .expect("a package crate's zip is the packer's own bytes")
}

/// Mount ONE bench_cross surface, bind the bodies, boot the Vm.
/// Bindings before the Vm, contract checked by `verify_against` at
/// boot.
fn vm_with_surface(mounted: rut_driver::Bundle) -> Vm {
    let mut program = rut_driver::Bundle::builder();
    for p in mounted.pkgs() {
        program = program.pkg(p.clone());
    }
    // the root DECLARES its use (the bench_cross pkg's names)
    program = program.pkg(
        rut_driver::Pkg::builder("app", SRC)
            .manifest(rut_driver::Manifest::lib("app", &["bench_cross"]))
            .build(),
    );
    let program = program.root("app").build();
    let ctx = program.host_pkg_ctx();
    let compiled = rut_driver::Session::builder()
        .bundle(program)
        .build()
        .compile()
        .unwrap();
    assert!(
        compiled.graph.diags.is_empty(),
        "{}",
        compiled
            .graph
            .diags
            .iter()
            .map(|d| d.msg.clone())
            .collect::<Vec<_>>()
            .join("\n")
    );
    let prog = compiled.graph.program.expect("compile");
    let limits = rut_vm::interp::Limits {
        fuel: Some(20_000_000),
        heap_limit_bytes: Some(16 * 1024 * 1024),
    };
    let mut hosts = rut_vm::interp::HostRegistry::new();
    for h in rut_bench_cross::pkg().hosts {
        hosts.install_host_pkg(&ctx, h);
    }
    hosts.verify_against(&ctx.flatten()); // the surface ↔ the bodies
    rut_vm::interp::Vm::builder()
        .program(Rc::new(prog))
        .limits(limits)
        .hosts(hosts)
        .build()
        .unwrap()
}

/// The committed pkg and the fixture mirror must declare the SAME
/// contract — one binding set serves both, so a drift between the two
/// surfaces is a boot panic or this assert, never a silent skew.
#[test]
fn both_surfaces_declare_the_same_contract() {
    let program_a = fixture_surface();
    let program_b = committed_surface();
    let ctx_a = program_a.host_pkg_ctx();
    let ctx_b = program_b.host_pkg_ctx();
    assert_eq!(ctx_a.flatten(), ctx_b.flatten());
    // and the binding set satisfies the contract exactly
    let mut hosts = rut_vm::interp::HostRegistry::new();
    for h in rut_bench_cross::pkg().hosts {
        hosts.install_host_pkg(&ctx_b, h);
    }
    hosts.verify_against(&ctx_b.flatten());
}

#[test]
fn nops_round_trip_through_the_crossing() {
    let mut vm = vm_with_surface(fixture_surface());
    assert_eq!(vm.call::<_, i64>("host_nop", (7i64,)).unwrap(), 7);
    assert_eq!(vm.call::<_, i64>("host_nop", (-5i64,)).unwrap(), -5);
    assert_eq!(vm.call::<_, i64>("host_nop4", (1i64, 2, 3, 4)).unwrap(), 10);
    assert_eq!(
        vm.call::<_, i64>("host_nop4", (-1i64, 1, -2, 2)).unwrap(),
        0
    );
    // the committed pkg drives identically (same contract, same bodies)
    let mut vm = vm_with_surface(committed_surface());
    assert_eq!(vm.call::<_, i64>("host_nop", (7i64,)).unwrap(), 7);
    assert_eq!(vm.call::<_, i64>("host_nop4", (1i64, 2, 3, 4)).unwrap(), 10);
}

#[test]
fn host_and_inline_twin_agree_on_a_sweep() {
    let mut vm = vm_with_surface(fixture_surface());
    assert_eq!(vm.call::<_, i64>("twins_agree", (10_000i64,)).unwrap(), 0);
}
