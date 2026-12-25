//! The run chain's mount refusals — a `use` head nothing offered
//! resolves (the program check carries the resolver's NoModule text,
//! pointing at the consumer manifest's `deps` table), and the two
//! builder doors that refuse a malformed text loudly at the door (the
//! compose lane's name door names `Pkg::builder`; the root door names
//! `BundleBuilder::root` and accepts only a package name or a mount-key
//! spelling). Re-pinned from `src/session/mod.rs`'s `#[cfg(test)]`
//! module (Phase 8): same scenarios through the run chain —
//! `programmatic_mount_sets_spec` died with it (internal plumbing;
//! its observable — a mounted pkg answers to its spec, first offer
//! wins — is pinned by `intent_api.rs` and the run-chain tests).

use rut_driver::RunError;

/// A bare world: one source module, nothing else offered.
fn bare(src: &str) -> rut_driver::Bundle {
    rut_driver::BundleBuilder::module("app", src).build()
}

#[test]
fn missing_module_names_the_manifest() {
    // the program check: `use missing::thing;` on a world that offers
    // nothing else refuses at `.compile()` — the resolver's NoModule
    // text, pointing at the consumer manifest's `deps` table
    let err = rut_driver::Session::builder()
        .bundle(bare(
            "import { thing } from \"missing\";\noffer function main() {}\n",
        ))
        .build()
        .compile()
        .expect_err("an unresolved use head refuses the run");
    let RunError { msg } = err;
    assert!(msg.contains("no package of that name is loaded"), "{msg}");
    assert!(msg.contains("missing"), "{msg}");
    assert!(msg.contains("`rut.jsonc` `deps`"), "{msg}");
}

#[test]
#[should_panic(
    expected = "Pkg::builder(`ink:host`): `ink:host` is not a package name — expected `[a-zA-Z0-9_]+`"
)]
fn pkg_builder_refuses_a_malformed_name() {
    // a name that is not a bare package name refuses at the builder
    // door, naming the door and the name law
    let _ = rut_driver::Pkg::builder("ink:host", "");
}

#[test]
#[should_panic(
    expected = "BundleBuilder::root(`just-a-name`): `just-a-name` is neither a package name nor a mount key — expected `[a-zA-Z0-9_]+` or `name@<16 hex>`"
)]
fn bundle_builder_root_refuses_a_malformed_key() {
    // the root door accepts a package name or a mount-key spelling and
    // refuses anything else at the door, naming the door and both
    // shapes
    let _ = rut_driver::Bundle::builder().root("just-a-name");
}
