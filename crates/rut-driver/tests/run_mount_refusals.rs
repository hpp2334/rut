//! The run chain's mount refusals — the two loud refusals the run
//! chain answers before any compile: a `use` head nothing offered
//! resolves (the closure check carries the resolver's NoModule text,
//! pointing at the consumer manifest's `deps` table), and a mount
//! whose spec is not a package name (the mount table's own law).
//! Re-pinned from `src/session/mod.rs`'s `#[cfg(test)]` module
//! (Phase 8): same scenarios through the run chain —
//! `programmatic_mount_sets_spec` died with it (internal plumbing;
//! its observable — a mounted pkg answers to its spec, first offer
//! wins — is pinned by `intent_api.rs` and the run-chain tests).

use rut_driver::{Mounted, RunError, RutRun};

/// A bare world: one source module, nothing else offered.
fn bare(src: &str) -> rut_driver::Bundle {
    rut_driver::BundleBuilder::module("app", src, rut_ast::parser::Mode::Impl).build()
}

#[test]
fn missing_module_names_the_manifest() {
    // the closure check: `use missing::thing;` on a world that offers
    // nothing else refuses at `.compile()` — the resolver's NoModule
    // text, pointing at the consumer manifest's `deps` table
    let err = rut_driver::Session::builder()
        .bundle(bare("use missing::thing;\nentry fn main() {}\n"))
        .build()
        .compile()
        .expect_err("an unresolved use head refuses the run");
    let RunError { msg } = err;
    assert!(msg.contains("no module with that name is mounted"), "{msg}");
    assert!(msg.contains("missing"), "{msg}");
    assert!(msg.contains("`rut.jsonc` `deps`"), "{msg}");
}

#[test]
fn malformed_specifier_refuses_the_mount() {
    // a spec that is not a bare package name (`ink:host` — and the
    // hyphenated shape) is the mount table's refusal, spelled at
    // `.compile()` where the world closes
    let err = RutRun::new()
        .mount(Mounted {
            spec: "ink:host".into(),
            ..Default::default()
        })
        .entrypoint("app")
        .compile()
        .expect_err("a non-package-name spec refuses the mount");
    assert!(
        err.msg.contains("`ink:host` is not a package name"),
        "{}",
        err.msg
    );
    assert!(
        err.msg
            .contains("expected `[a-zA-Z0-9_]+` or `name@<16 hex>`"),
        "{}",
        err.msg
    );
    // the hyphenated spelling refuses the same way
    let err = RutRun::new()
        .mount(Mounted {
            spec: "just-a-name".into(),
            ..Default::default()
        })
        .entrypoint("app")
        .compile()
        .expect_err("a hyphenated spec refuses the mount");
    assert!(
        err.msg.contains("`just-a-name` is not a package name"),
        "{}",
        err.msg
    );
}
