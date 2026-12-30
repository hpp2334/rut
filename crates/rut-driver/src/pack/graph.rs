//! The package graph laws shared by the walk and the packer: one
//! normalized path identity, one active-stack cycle message, and one
//! plain-path name-conflict message. The names in a cycle chain are the
//! manifest/package names (the root package name first).

use std::collections::BTreeSet;

use crate::fs::normalize;

/// One active path edge: its lexically normalized identity and the
/// package name the diagnostic chain spells.
#[derive(Clone, Debug)]
pub(crate) struct PathFrame {
    pub key: String,
    pub name: String,
}

/// The active path-dependency stack, keyed by the normalized directory
/// identity (`normalize(dir_key)`).
#[derive(Clone, Debug, Default)]
pub(crate) struct VisitGuard {
    active: BTreeSet<String>,
    stack: Vec<PathFrame>,
}

impl VisitGuard {
    pub(crate) fn new() -> VisitGuard {
        VisitGuard::default()
    }

    /// The exact cycle message when `dir_key` is already active,
    /// starting at the matched frame and closing with `closing_name`.
    pub(crate) fn cycle_if_active(&self, dir_key: &str, closing_name: &str) -> Option<String> {
        let key = normalize(dir_key);
        let pos = self.stack.iter().position(|frame| frame.key == key)?;
        Some(cycle_message(&self.stack[pos..], closing_name))
    }

    /// Push one active frame. Returns the cycle message instead when the
    /// identity is already active — callers check with
    /// [`VisitGuard::cycle_if_active`] first for the exact message.
    pub(crate) fn enter(&mut self, dir_key: &str, name: &str) -> Result<(), String> {
        let key = normalize(dir_key);
        if let Some(msg) = self.cycle_if_active(&key, name) {
            return Err(msg);
        }
        self.active.insert(key.clone());
        self.stack.push(PathFrame {
            key,
            name: name.to_string(),
        });
        Ok(())
    }

    /// Pop the most recent frame.
    pub(crate) fn leave(&mut self) {
        if let Some(frame) = self.stack.pop() {
            self.active.remove(&frame.key);
        }
    }
}

/// The shared refusal sentence for a path-dependency cycle: the chain
/// starts at the already-active frame and closes on `closing_name`.
pub(crate) fn cycle_message(chain: &[PathFrame], closing_name: &str) -> String {
    let mut names: Vec<&str> = chain.iter().map(|frame| frame.name.as_str()).collect();
    names.push(closing_name);
    let chain_text = names
        .iter()
        .map(|name| format!("`{name}`"))
        .collect::<Vec<_>>()
        .join(" -> ");
    format!("path dependency cycle: {chain_text}")
}

/// The shared refusal sentence for a plain path row whose dep key/name
/// is already claimed by a different directory package.
pub(crate) fn conflict_message(
    name: &str,
    existing_claimant: &str,
    existing_path: &str,
    new_claimant: &str,
    new_path: &str,
) -> String {
    format!(
        "package name conflict: `{name}` is claimed by `{existing_claimant}` (path {existing_path}) and `{new_claimant}` (path {new_path}) — one program has one package per name; use distinct dep keys or content-addressed identity dirs"
    )
}
