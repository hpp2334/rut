use rut_cli::logic::run::{run_offer, RunError};

/// The builder's boot refusal keeps the CLI's own class: a host row the
/// program declares and nothing binds is the boot join's refusal — the
/// VM is never constructed over it, and the failure surfaces under
/// `boot:`, never as a trap or a panic. (The boot class covers every
/// builder refusal; the program itself arrives finished — the compiler's
/// link ends by finishing it.)
#[test]
fn a_gate_refusal_is_the_boot_class() {
    // the real door: a composed world whose root declares a host row
    // and no `.host(..)` binds it
    let prog = rut_driver::BundleBuilder::module(
        "m",
        "export host function f() -> i64;\noffer function main() -> i64 {\n    return f();\n}\n",
    )
    .build();
    let compiled = rut_driver::Session::builder()
        .bundle(prog)
        .build()
        .compile()
        .expect("the world composes");
    assert!(
        compiled.graph.diags.is_empty(),
        "{}",
        compiled.render_diags()
    );
    match run_offer(compiled, "main", None) {
        Err(RunError::Boot(msg)) => {
            assert!(msg.contains("never bound"), "{msg}")
        }
        other => panic!("a gate refusal must be RunError::Boot, got {other:?}"),
    }
}
