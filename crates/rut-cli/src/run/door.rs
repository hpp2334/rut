//! the run door: the input-shape refusals — a `.d.rut` surface, the
//! runnable-unit allowlist, the host package.

/// Admit the input shape or refuse (exit 2); returns the path the rest
/// of the run uses. The allowlist is exactly two shapes: a package
/// directory carrying `rut.jsonc`, or a packed source zip (`.zip`).
pub(crate) fn admit(path: &str) -> &std::path::Path {
    if path.ends_with(".d.rut") {
        eprintln!("run: {path} is a declaration file (a `.d.rut` surface) — nothing to run");
        std::process::exit(2);
    }
    let p = std::path::Path::new(path);
    if p.is_dir() {
        // a directory without its manifest is not a runnable unit —
        // the manifest read is the packer's first gate, and its refusal
        // is a load-stage refusal (exit 2), not a compile failure
        if !p.join(rut_driver::bundle::MANIFEST_NAME).is_file() {
            eprintln!(
                "run: {} is not a runnable unit — no `rut.jsonc` manifest (a package directory \
                 needs one with a `name`, and the `src/mod.rut` body beside it; or run a packed \
                 source zip)",
                p.join(rut_driver::bundle::MANIFEST_NAME).display()
            );
            std::process::exit(2);
        }
        return p;
    }
    if p.is_file() && p.extension().is_some_and(|e| e == "zip") {
        return p;
    }
    // every program is a manifest'd dir or its packed source zip — a
    // loose file has no shape to fall back to
    eprintln!(
        "run: {path} is not a runnable unit — give a package directory (it needs a `rut.jsonc` \
         manifest with a `name`, and the `src/mod.rut` body beside it) or a packed source zip \
         (`.zip`)"
    );
    std::process::exit(2);
}

/// The host-shape spelling of the refusal, for the lane that holds the
/// decoded program: a host package's root is its `mod.d.rut` surface —
/// nothing to run.
pub(crate) fn refuse_host(archive: &rut_driver::Bundle, path: &str) {
    if archive.is_host() {
        eprintln!(
            "run: {path} is a host package — it carries a declaration surface, nothing to run; \
             bind its rows from the embedder \
             (`Session::builder().host(..)` — the binding lane)"
        );
        std::process::exit(2);
    }
}
