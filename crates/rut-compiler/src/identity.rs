//! A package key is `rut_compiler::Spec { pkg: Box<str>, hash: u64 }` —
//! the package's name and the fingerprint of the files it rides
//! (`rut.jsonc` plus everything under `src/`). Content identity — the
//! `deps/<name>@<fp16>/` law, the STRING half.
//! A package's identity is `name@<16 hex>` where fp16 is the first 16
//! hex chars of sha256 over its source tree; `@` is not in the spec
//! alphabet, so an identity can never collide with a bare package
//! name. Two identities of one name load side by side —
//! first-offer-wins becomes per-identity exact dedup.
//!
//! This module is the pure string half of that law: the identity
//! shape and the typed package key ([`Spec`]). It lives in the compiler
//! because the package table's resolve laws ([`crate::Compiler`]) carry
//! it on every load. The HASHING half — `fp16_of_tree` over a tree's
//! bytes — needs sha256 and stays in rut-driver's `bundle::identity`
//! (same law, one grammar, two crates: strings here, bytes there).
//!
//! The readers enforce the shape: source-zip dep dir names
//! (`deps/<identity>/`) and the identity-string doors. The packer
//! computes the fingerprint from the staged tree it is about to emit.

use crate::manifest::valid_pkg_name;

/// The `deps/` directory groups ride under — ONE level, every group.
pub const DEPS_DIR: &str = "deps";

/// The identity string: `name@fp16`.
pub fn identity(name: &str, fp16: &str) -> String {
    format!("{name}@{fp16}")
}

/// The identity-shape law: `<name>@<16 lowercase hex>` with `name` a
/// bare package name — answers the two halves. `valid_pkg_name` alone no
/// longer suffices for anything that may carry an identity.
pub fn parse_identity(s: &str) -> Option<(&str, &str)> {
    let (name, fp) = s.split_once('@')?;
    if !valid_pkg_name(name) || fp.len() != 16 || !fp.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    if fp.bytes().any(|b| b.is_ascii_uppercase()) {
        return None;
    }
    Some((name, fp))
}

/// Is `s` identity-shaped?
pub fn is_identity(s: &str) -> bool {
    parse_identity(s).is_some()
}

/// A package key — the session's address of one loaded package: its
/// name and the fingerprint of the files it rides. Valid by
/// construction: [`Spec::of`] and [`Spec::parse`] are the constructors.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Spec {
    /// the bare package name — the spelling a `use` head can write
    pkg: Box<str>,
    /// the package's fingerprint: the first 8 bytes of the sha256 over
    /// the riding set, as a number
    hash: u64,
}

impl Spec {
    /// The driver's constructor: a package's name and the fingerprint of its files.
    pub fn of(pkg: &str, hash: u64) -> Result<Spec, BadSpec> {
        if !valid_pkg_name(pkg) {
            return Err(BadSpec::name(pkg));
        }
        Ok(Spec {
            pkg: pkg.into(),
            hash,
        })
    }

    /// The identity-text door (`name@<16 hex>`): a carried export row's owner, a directory's name.
    pub fn parse(text: &str) -> Result<Spec, BadSpec> {
        let (name, fp) = parse_identity(text).ok_or_else(|| BadSpec::key(text))?;
        let hash = u64::from_str_radix(fp, 16).map_err(|_| BadSpec::key(text))?;
        Spec::of(name, hash).map_err(|_| BadSpec::key(text))
    }

    /// The bare half.
    pub fn pkg(&self) -> &str {
        &self.pkg
    }
}

impl std::fmt::Display for Spec {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}@{:016x}", self.pkg, self.hash)
    }
}

/// A text that names no package and no key. ONE home for its sentences.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BadSpec(String);

impl BadSpec {
    /// "`{text}` is not a package name — expected `[a-zA-Z0-9_]+`" (a name door: builders, row keys, `Spec::of`).
    pub fn name(text: &str) -> BadSpec {
        BadSpec(format!(
            "`{text}` is not a package name — expected `[a-zA-Z0-9_]+`"
        ))
    }

    /// "`{text}` is not a package key — expected `name@<16 hex>`" (a key-text door: `Spec::parse`).
    pub fn key(text: &str) -> BadSpec {
        BadSpec(format!(
            "`{text}` is not a package key — expected `name@<16 hex>`"
        ))
    }
}

impl std::fmt::Display for BadSpec {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for BadSpec {}
