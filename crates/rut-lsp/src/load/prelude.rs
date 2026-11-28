//! The engine prelude's mirror — `core`, the ONE ambient world file.
//! The engine auto-offers the real prelude to every compilation unit, so
//! the editor keeps exactly that asymmetry: `core` embeds here (no dep
//! lane can ever deliver it — a manifest's `core` row would be a
//! contradiction of the engine's own law), while EVERY other std pkg
//! is an ordinary third-party lib (manifest + store, or nothing). The
//! manifest/deps lane is std's one channel — the same walk that mounts
//! any url dep mounts the std source zips `rut new` scaffolds.
//!
//! The mirror mounts exactly like a dep's file: the ordinary Decl-mode
//! parse (the `.d.rut` filename convention), origin `core`, the store
//! mirror's path as its `src_path` (`.rut/core/core.d.rut` — the
//! definition layer jumps there, and every host anchors the relative
//! spelling at the real rut home), and the manifest-shape stamps
//! (`module`, mode). The locate doors VOUCH the store copy against
//! the embed ([`mirror_ok`]) — a missing or drifted copy drops the
//! jump, never a wrong jump. The ambient pair
//! (`StackTrace`, `panic` — `prelude builtin` spellings) keeps
//! completing plain in the bare tier exactly as the engine binds them,
//! while the import-gated `pub builtin` names derive at read (the
//! compiler's ambient split, mirrored).

use crate::env;
use crate::world::{File, Lane, Stamp};

/// the prelude's single embedded source — the engine's own decl file,
/// re-used from rut-driver's ONE canonical embed (no second include
/// can drift from it; the install lane writes the store copy from the
/// same const)
use rut_driver::CORE_DECL as CORE;

/// the prelude mirror's path — the store copy `rut install` writes,
/// spelled store-relative (`.rut/` + the tail
/// [`rut_driver::CORE_MIRROR`] owns: the wasm store spelling) so every
/// host anchors it at the real `$RUT_HOME`
pub(crate) const CORE_PATH: &str = ".rut/core/core.d.rut";

/// the store mirror's vouch — the copy at [`CORE_PATH`] must
/// byte-equal the embedded prelude ([`CORE`]), or the locate doors
/// drop the prelude's rows: a wrong jump is worse than none (the dep
/// store's own meta-vouch law). No env at all: no copy to vouch, the
/// rows drop.
pub(crate) fn mirror_ok(io: Option<&dyn env::Io>) -> bool {
    let Some(io) = io else {
        return false;
    };
    io.read(CORE_PATH)
        .is_some_and(|bytes| bytes == CORE.as_bytes())
}

/// the prelude's world file — the session's one ambient entry
/// (every other file in the world arrives through a lane: the dep
/// walk, the workspace scan, the open document). The stamp — origin,
/// true source path, module name, mode — is ONE record built here and
/// handed to the mount (never patched on after the fact).
pub fn index() -> File {
    File::from_src(
        Stamp {
            lane: Lane::Prelude,
            origin: "core".to_string(),
            src_path: Some(CORE_PATH.to_string()),
            module: Some("core".to_string()),
            mod_path: None,
            mode: crate::doc::mode_of(CORE_PATH),
        },
        CORE.to_string(),
    )
}
