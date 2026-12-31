//! The shared fake filesystem — [`MemFs`], the tests' in-memory
//! `BTreeMap` medium (the Phase 1 fake: all six doors, `remove_dir`
//! EMPTY-only like std so the depot's composed eviction exercises).
//! Served to every lane that needs a loader that is not the real
//! filesystem: the depot laws and the purity gate's seam-sufficiency
//! falsifier (the packer runs over this fake). Each test binary
//! compiles this module separately — a helper another binary uses
//! looks dead here.

#![allow(dead_code)]

use std::collections::BTreeMap;

use rut_driver::{Fs, FsError, Key, Stat};

/// The fake: files in a map keyed by the fs's own canonical rooted key
/// strings. Dirs are IMPLIED by the keys' prefixes (a map never holds a
/// dir row); `list` derives one level of children, `remove_dir` refuses
/// while any key rides the prefix — std's EMPTY-only law, so the
/// depot's composed eviction is the only way a whole entry clears.
pub struct MemFs {
    pub files: BTreeMap<String, Vec<u8>>,
}

impl MemFs {
    pub fn new() -> MemFs {
        MemFs {
            files: BTreeMap::new(),
        }
    }

    /// the file's bytes — the tests' window onto the layout
    pub fn file(&self, key: &str) -> Option<&[u8]> {
        self.files.get(key).map(|b| b.as_slice())
    }

    /// every key under `dir/` (the layout assertions' window)
    pub fn keys_under(&self, dir: &str) -> Vec<String> {
        let prefix = if dir == "/" {
            "/".to_string()
        } else {
            format!("{dir}/")
        };
        self.files
            .keys()
            .filter(|k| k.starts_with(&prefix))
            .cloned()
            .collect()
    }
}

fn prefix_of(dir: &Key) -> String {
    if dir.as_str() == "/" {
        "/".to_string()
    } else {
        format!("{}/", dir.as_str())
    }
}

impl Fs for MemFs {
    fn read(&self, key: &Key) -> Result<Vec<u8>, FsError> {
        self.files.get(key.as_str()).cloned().ok_or_else(|| {
            FsError::Io(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                format!("{key}: no such file"),
            ))
        })
    }

    fn list(&self, dir: &Key) -> Result<Vec<Stat>, FsError> {
        let prefix = prefix_of(dir);
        let mut names: BTreeMap<String, bool> = BTreeMap::new();
        for key in self.files.keys() {
            let Some(rest) = key.strip_prefix(&prefix) else {
                continue;
            };
            if rest.is_empty() {
                continue;
            }
            match rest.split_once('/') {
                // a deeper key implies the dir entry
                Some((name, _)) => {
                    names.insert(name.to_string(), true);
                }
                None => {
                    names.insert(rest.to_string(), false);
                }
            }
        }
        // dot entries skipped, std-faithful
        Ok(names
            .into_iter()
            .filter(|(name, _)| !name.starts_with('.'))
            .map(|(name, is_dir)| Stat::new(name, is_dir))
            .collect())
    }

    fn write(&mut self, key: &Key, bytes: &[u8]) -> Result<(), FsError> {
        self.files.insert(key.as_str().to_string(), bytes.to_vec());
        Ok(())
    }

    fn rename(&mut self, from: &Key, to: &Key) -> Result<(), FsError> {
        let prefix = prefix_of(from);
        let moving: Vec<String> = self
            .files
            .keys()
            .filter(|k| k.starts_with(&prefix))
            .cloned()
            .collect();
        let file = self.files.remove(from.as_str());
        if moving.is_empty() && file.is_none() {
            return Err(FsError::Other(format!("{from}: no such file")));
        }
        let to_prefix = if to.as_str() == "/" {
            String::new()
        } else {
            to.as_str().to_string()
        };
        if let Some(bytes) = file {
            self.files.insert(to_prefix.clone(), bytes);
        }
        for key in moving {
            let bytes = self.files.remove(&key).expect("the key just listed");
            let rest = key[prefix.len()..].to_string();
            self.files.insert(format!("{to_prefix}/{rest}"), bytes);
        }
        Ok(())
    }

    fn remove_file(&mut self, key: &Key) -> Result<(), FsError> {
        self.files
            .remove(key.as_str())
            .map(|_| ())
            .ok_or_else(|| FsError::Other(format!("{key}: no such file")))
    }

    fn remove_dir(&mut self, key: &Key) -> Result<(), FsError> {
        // std semantics: EMPTY-only — any key under the prefix refuses
        if !self.keys_under(key.as_str()).is_empty() {
            return Err(FsError::Other(format!("{key}: directory not empty")));
        }
        Ok(())
    }
}
