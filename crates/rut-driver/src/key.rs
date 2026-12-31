//! WALL 1a · the rooted key — a canonical rooted logical absolute path.
//! Every filesystem key in the driver is a [`Key`]: `/`-prefixed, no
//! empty/`.`/`..` segments, no trailing slash except the root. The only
//! relative operation is [`Key::resolve`]; pure string math — no
//! `std::path` ever enters.

use std::fmt;

/// A canonical rooted logical absolute key. Hosts resolve OS paths once
/// at the boundary (`rut_native::resolve_cwd`) and hand the driver a
/// `Key`; internally every relative step is [`Key::resolve`].
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Key(String);

impl Key {
    /// The root key — `/`.
    pub fn root() -> Key {
        Key("/".to_string())
    }

    /// Resolve `rel` against this key: an absolute `rel` starts from
    /// `/`; empty/`.` segments drop; `..` pops but never above `/`;
    /// repeated/trailing slashes collapse. Total — every result is
    /// canonical rooted.
    pub fn resolve(&self, rel: &str) -> Key {
        let mut segs: Vec<&str> = if rel.starts_with('/') {
            Vec::new()
        } else {
            self.0.split('/').filter(|s| !s.is_empty()).collect()
        };
        for seg in rel.split('/') {
            match seg {
                "" | "." => {}
                ".." => {
                    segs.pop();
                }
                s => segs.push(s),
            }
        }
        if segs.is_empty() {
            Key::root()
        } else {
            Key(format!("/{}", segs.join("/")))
        }
    }

    /// The canonical spelling — starts with `/`, never ends with `/`
    /// except the root itself.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The containing directory key (`/a` → `/`, `/a/b` → `/a`, `/` → `/`).
    pub(crate) fn parent(&self) -> Key {
        if self.0 == "/" {
            return Key::root();
        }
        match self.0.rsplit_once('/') {
            Some((parent, _)) => Key::root().resolve(parent),
            None => Key::root(),
        }
    }
}

impl fmt::Display for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}
