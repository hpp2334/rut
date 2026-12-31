//! Why a use path did not resolve — the resolver's error currency.
//! The Display texts are the resolver's law (byte-for-byte); the
//! `std::fmt::Display`/`std::error::Error` impls are hand-written —
//! the crate's dependency line is exactly `rut-ast`, `rut-abi`,
//! `rut-wasmcheck` and `wasm-encoder`, so
//! thiserror cannot ride (the wording matches the retired derive
//! exactly).

/// Why a use path did not resolve. A miss points at the consumer
/// manifest — the `[deps]` table (or the host) decides what exists.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ResolveError {
    /// not `[a-zA-Z0-9_]+`
    BadSpec { spec: String },
    /// no package with that exact name is loaded
    NoModule { spec: String },
    /// the reserved head found no engine tree: none is loaded, or the
    /// package of that name is not the engine's own bytes
    NoPrelude { spec: String, loaded: bool },
    /// several identities of one bare name are loaded (coexistence) —
    /// a bare `use` head cannot name one; a source consumer arrives
    /// through its own dep row
    Ambiguous {
        spec: String,
        n: usize,
        list: String,
    },
    /// D5: the name IS loaded — the program brought it in — but the
    /// CONSUMER does not declare it. Nameability is declaration-scoped:
    /// a pkg may `use` exactly the heads its own manifest names (`deps`
    /// ∪ the program root's `dev-deps`). Names the head,
    /// the declare edge (who declared it in — the `declared_by` provenance
    /// edge; a hand offer has none and renders the structural
    /// "offered by the host" spelling), the consumer, and the fix.
    /// `via`/`fix` carry the two renderings, computed in
    /// `not_declared`.
    NotDeclared {
        head: String,
        consumer: String,
        via: String,
        fix: String,
    },
}

impl std::fmt::Display for ResolveError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ResolveError::BadSpec { spec } => write!(
                f,
                "malformed package name `{spec}` — package names are bare `[a-zA-Z0-9_]+` identifiers"
            ),
            ResolveError::NoModule { spec } => write!(
                f,
                "cannot resolve `{spec}` — no package of that name is loaded; declare it in your `rut.jsonc` `deps`"
            ),
            ResolveError::NoPrelude {
                spec,
                loaded: true,
            } => write!(
                f,
                "cannot resolve `{spec}` — a package of that name is loaded, but it is not the engine's own tree; the reserved name admits only the engine's bytes"
            ),
            ResolveError::NoPrelude {
                spec,
                loaded: false,
            } => write!(
                f,
                "cannot resolve `{spec}` — no engine tree is loaded; the prelude rides the toolchain (every linked world auto-offers it), never a manifest row"
            ),
            ResolveError::Ambiguous { spec, n, list } => write!(
                f,
                "cannot resolve `{spec}` — {n} identities of that name are loaded ({list}); \
                 a bare use head is ambiguous under coexistence — load one of them under its bare name, \
                 or declare the dep row your consumer reaches it through"
            ),
            ResolveError::NotDeclared {
                head,
                consumer,
                via,
                fix,
            } => write!(
                f,
                "cannot resolve `{head}` — `{head}` is in this program ({via}) but `{consumer}` does not declare it; {fix}"
            ),
        }
    }
}

impl std::error::Error for ResolveError {}

impl ResolveError {
    /// D5's two renderings of the declare edge and the fix. A walked
    /// (or source-zip group) consumer names its declarer and the jsonc row
    /// to add; a hand-offered one (no `declared_by` edge) gets the
    /// STRUCTURAL spelling — the host builds manifests in memory, so
    /// the fix names the builder doors, never a file.
    pub(crate) fn not_declared(head: &str, consumer: &str, via: Option<&str>) -> ResolveError {
        let (via, fix) = match via {
            Some(declarer) => (
                format!("declared by `{declarer}`"),
                format!("add \"{head}\": {{ \"path\": \"..\" }} to `{consumer}`'s `rut.jsonc` `deps`"),
            ),
            None => (
                "offered by the host".to_string(),
                format!(
                    "declare it in the pkg's manifest — `Manifest::lib(\"{consumer}\", &[\"{head}\"])` or a `\"deps\"` row through `parse_manifest(..)`"
                ),
            ),
        };
        ResolveError::NotDeclared {
            head: head.to_string(),
            consumer: consumer.to_string(),
            via,
            fix,
        }
    }
}
