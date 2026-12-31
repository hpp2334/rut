//! Shared receiver-side handles for reference types (`string`, `bytes`,
//! `[T]`, `map<K, V>`) crossing the host boundary.
//!
//! A handle is an `Rc`-backed view of a receiver-local snapshot: cloning
//! is O(1), slicing shares the same backing storage with no copy, and
//! converting to owned Rust data is the explicit `to_string()`/`to_vec()`
//! exit. Handles are single-threaded (`!Send`/`!Sync`) like the guest
//! execution model; a host that wants OS threads copies to owned data
//! first.
//!
//! This module lives behind `rut-abi`'s non-default `alloc` feature so
//! the copy/wire tables stay `no_std` and allocation-free.

use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec::Vec;
use core::fmt;
use core::hash::{Hash, Hasher};

/// The error returned when a byte handle is not valid UTF-8.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct RutHandleError;

impl fmt::Display for RutHandleError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("invalid UTF-8")
    }
}

impl core::error::Error for RutHandleError {}

/// A shared handle to a UTF-8 string snapshot (rut `string`).
///
/// Backed by one `Rc` byte buffer plus a valid-UTF-8 range. Cloning and
/// slicing share the backing with no byte copy.
#[derive(Clone)]
pub struct RutStringHandle {
    data: Rc<Vec<u8>>,
    start: usize,
    end: usize,
}

impl RutStringHandle {
    /// Build a handle over a validated copy of `rb`'s bytes, sharing the
    /// same backing storage with no copy.
    pub fn from_bytes(rb: RutBytesHandle) -> Result<RutStringHandle, RutHandleError> {
        if core::str::from_utf8(rb.as_slice()).is_err() {
            return Err(RutHandleError);
        }
        Ok(RutStringHandle {
            data: rb.data,
            start: rb.start,
            end: rb.end,
        })
    }

    /// The string's length in Unicode codepoints (matches rut `string.length`).
    pub fn len(&self) -> usize {
        self.as_str().chars().count()
    }

    /// The string's length in bytes.
    pub fn byte_len(&self) -> usize {
        self.end - self.start
    }

    pub fn is_empty(&self) -> bool {
        self.start == self.end
    }

    /// Borrow the receiver-side backing as `&str`; no copy.
    pub fn as_str(&self) -> &str {
        // SAFETY: every constructor validates UTF-8 (or copies from a
        // `&str`), and `slice` splits on codepoint boundaries.
        unsafe { core::str::from_utf8_unchecked(&self.data[self.start..self.end]) }
    }

    /// Slice by codepoint indices (rut `string.slice`), sharing the same
    /// backing storage. Panics when the bounds are out of range or reversed.
    pub fn slice(&self, from: usize, to: usize) -> RutStringHandle {
        let s = self.as_str();
        let start = codepoint_byte(s, from);
        let end = codepoint_byte(s, to);
        match (start, end) {
            (Some(a), Some(b)) if a <= b => RutStringHandle {
                data: Rc::clone(&self.data),
                start: self.start + a,
                end: self.start + b,
            },
            _ => panic!("RutStringHandle::slice codepoint range out of bounds"),
        }
    }

    /// The explicit owned-`String` exit — copies the string's bytes.
    #[allow(
        clippy::inherent_to_string,
        clippy::inherent_to_string_shadow_display,
        reason = "the explicit owned-String exit is part of the handle API"
    )]
    pub fn to_string(&self) -> String {
        String::from(self.as_str())
    }
}

fn codepoint_byte(s: &str, index: usize) -> Option<usize> {
    s.char_indices()
        .map(|(i, _)| i)
        .chain(core::iter::once(s.len()))
        .nth(index)
}

impl From<&str> for RutStringHandle {
    fn from(s: &str) -> RutStringHandle {
        let data = Rc::new(s.as_bytes().to_vec());
        let end = data.len();
        RutStringHandle {
            data,
            start: 0,
            end,
        }
    }
}

impl From<String> for RutStringHandle {
    fn from(s: String) -> RutStringHandle {
        let data = Rc::new(s.into_bytes());
        let end = data.len();
        RutStringHandle {
            data,
            start: 0,
            end,
        }
    }
}

impl From<&String> for RutStringHandle {
    fn from(s: &String) -> RutStringHandle {
        RutStringHandle::from(s.as_str())
    }
}

impl PartialEq for RutStringHandle {
    fn eq(&self, other: &Self) -> bool {
        self.as_str() == other.as_str()
    }
}

impl Eq for RutStringHandle {}

impl Hash for RutStringHandle {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.as_str().hash(state);
    }
}

impl fmt::Display for RutStringHandle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl fmt::Debug for RutStringHandle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(self.as_str(), f)
    }
}

/// A shared handle to a byte-buffer snapshot (rut `bytes`).
#[derive(Clone)]
pub struct RutBytesHandle {
    data: Rc<Vec<u8>>,
    start: usize,
    end: usize,
}

impl RutBytesHandle {
    pub fn len(&self) -> usize {
        self.end - self.start
    }

    pub fn is_empty(&self) -> bool {
        self.start == self.end
    }

    /// Borrow the receiver-side backing; no copy.
    pub fn as_slice(&self) -> &[u8] {
        &self.data[self.start..self.end]
    }

    pub fn get(&self, index: usize) -> Option<u8> {
        self.as_slice().get(index).copied()
    }

    /// Slice by byte offsets, sharing the same backing storage. Panics
    /// when the bounds are out of range or reversed.
    pub fn slice(&self, from: usize, to: usize) -> RutBytesHandle {
        assert!(
            from <= to && to <= self.len(),
            "RutBytesHandle::slice byte range out of bounds"
        );
        RutBytesHandle {
            data: Rc::clone(&self.data),
            start: self.start + from,
            end: self.start + to,
        }
    }

    /// The explicit owned-`Vec<u8>` exit — copies the bytes.
    pub fn to_vec(&self) -> Vec<u8> {
        self.as_slice().to_vec()
    }
}

impl From<&[u8]> for RutBytesHandle {
    fn from(bytes: &[u8]) -> RutBytesHandle {
        let data = Rc::new(bytes.to_vec());
        let end = data.len();
        RutBytesHandle {
            data,
            start: 0,
            end,
        }
    }
}

impl From<Vec<u8>> for RutBytesHandle {
    fn from(bytes: Vec<u8>) -> RutBytesHandle {
        let data = Rc::new(bytes);
        let end = data.len();
        RutBytesHandle {
            data,
            start: 0,
            end,
        }
    }
}

impl From<&Vec<u8>> for RutBytesHandle {
    fn from(bytes: &Vec<u8>) -> RutBytesHandle {
        RutBytesHandle::from(bytes.as_slice())
    }
}

impl PartialEq for RutBytesHandle {
    fn eq(&self, other: &Self) -> bool {
        self.as_slice() == other.as_slice()
    }
}

impl Eq for RutBytesHandle {}

impl Hash for RutBytesHandle {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.as_slice().hash(state);
    }
}

impl fmt::Debug for RutBytesHandle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(self.as_slice(), f)
    }
}

/// A shared handle to an array snapshot (rut `[T]`).
pub struct RutArrayHandle<T> {
    data: Rc<Vec<T>>,
    start: usize,
    end: usize,
}

impl<T> Clone for RutArrayHandle<T> {
    fn clone(&self) -> Self {
        RutArrayHandle {
            data: Rc::clone(&self.data),
            start: self.start,
            end: self.end,
        }
    }
}

impl<T: Clone> RutArrayHandle<T> {
    /// Build a handle from the producer's owned elements.
    pub fn from_vec(elements: Vec<T>) -> RutArrayHandle<T> {
        let data = Rc::new(elements);
        let end = data.len();
        RutArrayHandle {
            data,
            start: 0,
            end,
        }
    }

    pub fn len(&self) -> usize {
        self.end - self.start
    }

    pub fn is_empty(&self) -> bool {
        self.start == self.end
    }

    pub fn get(&self, index: usize) -> Option<T> {
        if index < self.len() {
            Some(self.data[self.start + index].clone())
        } else {
            None
        }
    }

    /// Slice by element indices, sharing the same backing storage. Panics
    /// when the bounds are out of range or reversed.
    pub fn slice(&self, from: usize, to: usize) -> RutArrayHandle<T> {
        assert!(
            from <= to && to <= self.len(),
            "RutArrayHandle::slice element range out of bounds"
        );
        RutArrayHandle {
            data: Rc::clone(&self.data),
            start: self.start + from,
            end: self.start + to,
        }
    }

    pub fn iter(&self) -> impl Iterator<Item = T> + '_ {
        self.data[self.start..self.end].iter().cloned()
    }

    /// The explicit owned-`Vec<T>` exit — clones the elements.
    pub fn to_vec(&self) -> Vec<T> {
        self.iter().collect()
    }
}

impl<T: fmt::Debug> fmt::Debug for RutArrayHandle<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list()
            .entries(self.data[self.start..self.end].iter())
            .finish()
    }
}

impl<T: Clone> From<Vec<T>> for RutArrayHandle<T> {
    fn from(elements: Vec<T>) -> RutArrayHandle<T> {
        RutArrayHandle::from_vec(elements)
    }
}

impl<T: Clone> FromIterator<T> for RutArrayHandle<T> {
    fn from_iter<I: IntoIterator<Item = T>>(iter: I) -> RutArrayHandle<T> {
        RutArrayHandle::from_vec(iter.into_iter().collect())
    }
}

/// A shared handle to a map snapshot (rut `map<K, V>`).
pub struct RutMapHandle<K, V> {
    entries: Rc<Vec<(K, V)>>,
}

impl<K, V> Clone for RutMapHandle<K, V> {
    fn clone(&self) -> Self {
        RutMapHandle {
            entries: Rc::clone(&self.entries),
        }
    }
}

impl<K: PartialEq, V: Clone> RutMapHandle<K, V> {
    /// Build a handle from the producer's owned entries.
    pub fn from_entries(entries: Vec<(K, V)>) -> RutMapHandle<K, V> {
        RutMapHandle {
            entries: Rc::new(entries),
        }
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn get(&self, key: &K) -> Option<V> {
        self.entries
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.clone())
    }

    pub fn contains_key(&self, key: &K) -> bool {
        self.entries.iter().any(|(k, _)| k == key)
    }
}

impl<K: Clone, V: Clone> RutMapHandle<K, V> {
    pub fn iter(&self) -> impl Iterator<Item = (K, V)> + '_ {
        self.entries.iter().map(|(k, v)| (k.clone(), v.clone()))
    }

    /// The explicit owned-`Vec<(K, V)>` exit — clones the entries.
    pub fn to_vec(&self) -> Vec<(K, V)> {
        self.iter().collect()
    }
}

impl<K: fmt::Debug, V: fmt::Debug> fmt::Debug for RutMapHandle<K, V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_map()
            .entries(self.entries.iter().map(|(k, v)| (k, v)))
            .finish()
    }
}

impl<K: PartialEq, V: Clone> From<Vec<(K, V)>> for RutMapHandle<K, V> {
    fn from(entries: Vec<(K, V)>) -> RutMapHandle<K, V> {
        RutMapHandle::from_entries(entries)
    }
}

impl<K: PartialEq, V: Clone> FromIterator<(K, V)> for RutMapHandle<K, V> {
    fn from_iter<I: IntoIterator<Item = (K, V)>>(iter: I) -> RutMapHandle<K, V> {
        RutMapHandle::from_entries(iter.into_iter().collect())
    }
}
