use rut_cli::logic::run::{run_offer, RunError};

/// The engine's boot refusal keeps the CLI's own class: a host row the
/// program declares and nothing binds fails at provider selection under
/// `boot:` — never as a trap or a panic.
#[test]
fn a_missing_provider_is_the_boot_class() {
    // the real door: a composed world whose root declares a host row
    // and no bundle carries a provider for it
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
    assert!(compiled.diags().is_empty(), "{}", compiled.render_diags());
    match run_offer(compiled, "main", None, &[], &mut |_| {}) {
        Err(RunError::Boot(msg)) => {
            assert!(msg.contains("provider") || msg.contains("missing"), "{msg}");
        }
        other => panic!("a missing provider must be RunError::Boot, got {other:?}"),
    }
}
