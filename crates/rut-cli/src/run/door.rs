//! the run door: the input-shape refusals — a `.d.rut` surface, the
//! runnable-unit allowlist, the `--symbols` pairing, the host bundle.

/// Admit the input shape or refuse (exit 2); returns the path the rest
/// of the run uses.
pub(crate) fn admit<'a>(path: &'a str, symbols: Option<&str>) -> &'a std::path::Path {
    if path.ends_with(".d.rut") {
        eprintln!("run: {path} is a declaration file (a `.d.rut` surface) — nothing to run");
        std::process::exit(2);
    }
    // the door is an EXPLICIT ALLOWLIST: a package directory (`rut.jsonc`)
    // or a packed archive (`.rutbundle`) — every program is a manifest'd
    // dir, so there is no loose-file shape to fall back to
    let p = std::path::Path::new(path);
    if !(p.is_dir() || p.extension().is_some_and(|e| e == "rutbundle")) {
        eprintln!(
            "run: {path} is not a runnable unit — a package directory needs a `rut.jsonc` \
             (`{{\"name\": \"…\"}}`) and a `src/mod.rut` body beside it (the `entry fn` \
             lives in the body; a spelled `entry.type` names a declaration surface, not a \
             program — JSONC: `//` comments and trailing commas are legal), or run a \
             packed `.rutbundle`"
        );
        std::process::exit(2);
    }
    // the symbol table is opt-in against a packed archive: the
    // source/dir lanes compile fresh and need no map — a
    // mismatched input is a usage error, never a silent ignore
    if symbols.is_some() && !(p.is_file() && p.extension().is_some_and(|e| e == "rutbundle")) {
        eprintln!(
            "run: --symbols restores a packed archive's symbol table — give a compiled \
             `.rutbundle` (a source or directory input compiles fresh and needs no map)"
        );
        std::process::exit(2);
    }
    // a directory without its manifest is not a runnable unit either —
    // the manifest read is the packer's first gate, and its refusal is
    // a load-stage refusal (exit 2), not a compile failure (exit 1)
    if p.is_dir() && !p.join("rut.jsonc").is_file() {
        eprintln!(
            "run: {} is not a runnable unit — no `rut.jsonc` manifest (a package directory \
             needs one, or run a packed `.rutbundle`)",
            p.join("rut.jsonc").display()
        );
        std::process::exit(2);
    }
    p
}

/// The archive-shape spelling of the host refusal, for the lanes that
/// hold the decoded handle (a cached entry, a direct `.rutbundle`, the
/// freshly packed miss lane): a host archive's root is its `mod.d.rut`
/// surface — nothing to run.
pub(crate) fn refuse_host_archive(archive: &rut_driver::Bundle, path: &str) {
    if archive.is_host() {
        eprintln!(
            "run: {path} is a host bundle — it carries a declaration surface, \
             nothing to run; bind its rows from the embedder \
             (`Session::builder().host(..)` — the binding lane)"
        );
        std::process::exit(2);
    }
}
