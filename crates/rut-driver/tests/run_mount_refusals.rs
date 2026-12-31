//! The run chain's compose doors — a `use` head nothing offered
//! resolves is a compile diagnostic on `CompiledRun::graph.diags` (the
//! resolver's NoModule text, pointing at the consumer manifest's `deps`
//! table, filed and spanned), and the two builder doors that refuse a
//! malformed text loudly at the door (the compose lane's name door
//! names `Pkg::builder`; the root door names `BundleBuilder::root` and
//! accepts only a package name or a mount-key spelling). Re-pinned from
//! `src/session/mod.rs`'s `#[cfg(test)]` module (Phase 8): same scenarios
//! through the run chain — `programmatic_mount_sets_spec` died with it
//! (internal plumbing; its observable — a mounted pkg answers to its
//! spec, first offer wins — is pinned by `intent_api.rs` and the
//! run-chain tests).

mod common;
/// A bare world: one source module, nothing else offered.
fn bare(src: &str) -> rut_driver::Bundle {
    rut_driver::BundleBuilder::module("app", src).build()
}

#[test]
fn missing_module_names_the_manifest() {
    // the compile's program check: `use missing::thing;` on a world
    // that offers nothing else lands its NoModule text on the graph
    // diags, pointing at the consumer manifest's `deps` table
    let compiled = rut_driver::Session::builder()
        .bundle(bare(
            "import { thing } from \"missing\";\noffer function main() {}\n",
        ))
        .build()
        .compile()
        .expect("shaping/composing is fine; the miss is a compile diagnostic");
    assert!(common::GraphOutput::from_compiled(compiled.clone())
        .program
        .is_none());
    let d = &common::GraphOutput::from_compiled(compiled.clone()).diags[0];
    assert_eq!(d.file, "app");
    assert!(
        d.message.contains("no package of that name is loaded"),
        "{}",
        d.message
    );
    assert!(d.message.contains("missing"), "{}", d.message);
    assert!(d.message.contains("`rut.jsonc` `deps`"), "{}", d.message);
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
