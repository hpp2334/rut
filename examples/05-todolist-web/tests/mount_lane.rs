//! P3 of the appkit-retirement proof (restructure survey §2.5/§5.2):
//! THE TWO LANES AGREE. The native lane walks the MANIFEST
//! (the moved walk over `rut/` — the manifest is the truth); the
//! wasm lane offers the MIRROR (`mirror_pkgs` — one `Pkg` per
//! package, because wasm has no filesystem and the app's source crosses
//! the ABI). The mirror cannot drift: this test pins the two closures to
//! the same offered-name set, the same host-fn surface, and — the
//! strongest form — the same compiled binary. (P1 is every green
//! suite here: the packages offer SEPARATELY, no concatenation
//! anywhere; P2 lives in `app_law.rs`.)

use std::collections::BTreeSet;

use todolist_web::mount;

#[test]
fn the_manifest_lane_and_the_mirror_lane_agree() {
    // the manifest: the rut/ project root and its closure — the walk's
    // own yield, `web` offered (the embedder half). The composed
    // program carries no root field — the walk's root name rides the
    // root-first pkg (the mount-order law)
    let manifest = mount::project().expect("the rut/ project mounts");
    assert_eq!(
        manifest.pkgs()[0].name(),
        "app",
        "the project root is the app"
    );

    // the mirror: the same closure, offered by hand
    let mirror = mount::mirror_pkgs().expect("the mirror mounts");

    // same offered-name set. The mirror holds every package BUT the
    // root — the app's tree crosses the ABI (loader.js fetches the
    // module rows), which is the one thing an in-memory offer cannot
    // fetch. The lanes spell their mount keys differently (the walk's
    // dep groups ride content identities, the mirror's offers the bare
    // names) — the pin reads the bare-name half, the name the host-row
    // scopes spell.
    let mut manifest_names: BTreeSet<String> = manifest
        .pkgs()
        .iter()
        .map(|p| rut_driver::bundle::identity::mount_name(p.name()).to_string())
        .collect();
    let mut mirror_names: BTreeSet<String> = mirror
        .iter()
        .map(|p| rut_driver::bundle::identity::mount_name(p.name()).to_string())
        .collect();
    // the `web` surface rides NEITHER lane's walk — both offer it by
    // hand (the embedder half); the mirror's app source crosses the ABI
    manifest_names.insert("web".to_string());
    mirror_names.insert("app".to_string());
    assert_eq!(
        manifest_names, mirror_names,
        "the mirror drifted from the manifest — mirror_pkgs must offer \
         exactly rut/biz/rut.jsonc's closure (minus the ABI root)"
    );

    // same host surface: the `.d.rut` pkg rides the manifest (its
    // registration scope IS the pkg name), and the mirror states the
    // same rows
    let mirror_program = mirror
        .iter()
        .fold(rut_driver::Bundle::builder(), |b, p| b.pkg(p.clone()))
        .build();
    assert_eq!(
        mount::expected_host_fns(&manifest),
        mirror_program.expected_host_fns(),
        "the two lanes declare different host surfaces"
    );

    // and the strongest form: the same compiled binary. Both lanes
    // compile the same closure from the same module tree — identical
    // programs is what "the manifest is the truth, the mirror is its
    // mirror" means when it is TRUE.
    let from_manifest =
        mount::verified(&mount::compile_walk(&manifest).expect("the manifest lane compiles"))
            .expect("the manifest lane's binary verifies");
    let from_mirror = mount::verified(
        &mount::compile_app(mount::mirror_run().expect("the mirror mounts"))
            .expect("the mirror lane compiles"),
    )
    .expect("the mirror lane's binary verifies");
    assert_eq!(
        rut_core::binary::encode(&from_manifest),
        rut_core::binary::encode(&from_mirror),
        "the two lanes compiled different programs — the mirror drifted"
    );
}
