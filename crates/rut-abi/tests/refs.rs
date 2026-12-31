#![cfg(feature = "alloc")]

use rut_abi::{RutArrayHandle, RutBytesHandle, RutHandleError, RutMapHandle, RutStringHandle};
use std::cell::Cell;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::rc::Rc;

fn hash_of<T: Hash>(value: &T) -> u64 {
    let mut hasher = DefaultHasher::new();
    value.hash(&mut hasher);
    hasher.finish()
}

#[test]
fn string_handle_clone_and_slice_share_backing() {
    let original = RutStringHandle::from("héllo wörld");
    assert_eq!(original.len(), 11);
    assert_eq!(original.byte_len(), 13);
    assert!(!original.is_empty());

    // Clone is O(1) and points at the same backing bytes.
    let cloned = original.clone();
    assert_eq!(cloned.as_str().as_ptr(), original.as_str().as_ptr());
    assert_eq!(cloned.as_str(), "héllo wörld");

    // Codepoint slice shares the backing range (not a fresh buffer).
    let part = original.slice(1, 5);
    assert_eq!(part.as_str(), "éllo");
    assert_eq!(part.len(), 4);
    assert_eq!(part.byte_len(), 5);
    let base = original.as_str().as_ptr() as usize;
    let end = base + original.byte_len();
    let p = part.as_str().as_ptr() as usize;
    assert!(p >= base && p + part.byte_len() <= end);
    // Original is unaffected.
    assert_eq!(original.as_str(), "héllo wörld");

    // An empty slice still views the backing and renders empty.
    let empty = original.slice(2, 2);
    assert!(empty.is_empty());
    assert_eq!(empty.as_str(), "");
    assert_eq!(empty.len(), 0);

    // Dropping the original keeps the slice's shared backing alive.
    drop(original);
    assert_eq!(part.as_str(), "éllo");

    // The full-range slice round-trips.
    let full = part.slice(0, part.len());
    assert_eq!(full.as_str(), "éllo");

    // From<String> and Display.
    let owned = RutStringHandle::from(String::from("abc"));
    assert_eq!(format!("{owned}"), "abc");
    assert_eq!(owned.to_string(), "abc");
}

#[test]
fn string_handle_slice_panics_out_of_range() {
    let h = RutStringHandle::from("abc");
    assert!(std::panic::catch_unwind(|| h.slice(0, 4)).is_err());
    assert!(std::panic::catch_unwind(|| h.slice(2, 1)).is_err());
    assert!(std::panic::catch_unwind(|| h.slice(1, 2).slice(0, 2)).is_err());
}

#[test]
fn string_handle_to_string_copies() {
    let h = RutStringHandle::from("abc");
    let mut owned = h.to_string();
    owned.push('!');
    assert_eq!(owned, "abc!");
    assert_eq!(h.as_str(), "abc");
    assert_eq!(h.byte_len(), 3);
}

#[test]
fn string_handle_equality_and_hash_are_content_based() {
    let a = RutStringHandle::from("same");
    let b = RutStringHandle::from(String::from("same"));
    let c = RutStringHandle::from("other");
    assert_eq!(a, b);
    assert_ne!(a, c);
    assert_eq!(hash_of(&a), hash_of(&b));
    assert_ne!(hash_of(&a), hash_of(&c));
    // Slices compare by their content.
    assert_eq!(a.slice(1, 3), RutStringHandle::from("am"));
}

#[test]
fn bytes_handle_clone_slice_and_owned_copy() {
    let bytes = RutBytesHandle::from(&b"abcdef"[..]);
    assert_eq!(bytes.len(), 6);
    assert!(!bytes.is_empty());
    assert_eq!(bytes.get(0), Some(b'a'));
    assert_eq!(bytes.get(5), Some(b'f'));
    assert_eq!(bytes.get(6), None);

    let cloned = bytes.clone();
    assert_eq!(cloned.as_slice().as_ptr(), bytes.as_slice().as_ptr());

    let part = bytes.slice(1, 4);
    assert_eq!(part.as_slice(), b"bcd");
    let base = bytes.as_slice().as_ptr() as usize;
    let end = base + bytes.len();
    let p = part.as_slice().as_ptr() as usize;
    assert!(p >= base && p + part.len() <= end);
    assert_eq!(bytes.as_slice(), b"abcdef");

    let empty = bytes.slice(2, 2);
    assert!(empty.is_empty());
    assert_eq!(empty.as_slice(), b"");

    drop(bytes);
    assert_eq!(part.as_slice(), b"bcd");

    let mut owned = part.to_vec();
    owned.push(0xff);
    assert_eq!(owned, b"bcd\xff");
    assert_eq!(part.as_slice(), b"bcd");

    let from_vec = RutBytesHandle::from(vec![1u8, 2, 3]);
    assert_eq!(from_vec.to_vec(), vec![1, 2, 3]);
    assert_eq!(from_vec.get(1), Some(2));
}

#[test]
fn owned_vec_construction_moves_into_shared_backing() {
    // Vec<u8> moves into the Rc backing; the data pointer is unchanged.
    let bytes = vec![1u8, 2, 3, 4];
    let ptr = bytes.as_ptr();
    let handle = RutBytesHandle::from(bytes);
    assert_eq!(handle.as_slice().as_ptr(), ptr);
    let slice = handle.slice(1, 3);
    assert_eq!(slice.as_slice().as_ptr() as usize, ptr as usize + 1);
    assert_eq!(slice.as_slice(), &[2, 3]);

    // String moves into the shared backing without copying its bytes.
    let text = String::from("héllo");
    let ptr = text.as_ptr();
    let handle = RutStringHandle::from(text);
    assert_eq!(handle.as_str().as_ptr(), ptr);
    assert_eq!(
        handle.slice(1, 3).as_str().as_ptr() as usize,
        ptr as usize + 1
    );

    // from_bytes adopts the byte handle's backing with no copy.
    let bytes = vec![b'x', b'y', b'z'];
    let ptr = bytes.as_ptr();
    let bytes_handle = RutBytesHandle::from(bytes);
    assert_eq!(bytes_handle.as_slice().as_ptr(), ptr);
    let text = RutStringHandle::from_bytes(bytes_handle).expect("valid UTF-8");
    assert_eq!(text.as_str().as_ptr(), ptr);
    assert_eq!(text.as_str(), "xyz");
}

#[test]
fn bytes_handle_slice_panics_out_of_range() {
    let h = RutBytesHandle::from(&b"abc"[..]);
    assert!(std::panic::catch_unwind(|| h.slice(0, 4)).is_err());
    assert!(std::panic::catch_unwind(|| h.slice(3, 2)).is_err());
}

#[test]
fn bytes_handle_equality_and_hash_are_content_based() {
    let a = RutBytesHandle::from(&b"same"[..]);
    let b = RutBytesHandle::from(Vec::from(b"same"));
    let c = RutBytesHandle::from(&b"other"[..]);
    assert_eq!(a, b);
    assert_ne!(a, c);
    assert_eq!(hash_of(&a), hash_of(&b));
    assert_ne!(hash_of(&a), hash_of(&c));
}

#[test]
fn string_from_bytes_validates_utf8_and_shares_backing() {
    let bytes = RutBytesHandle::from(&b"h\xc3\xa9llo"[..]);
    let text = RutStringHandle::from_bytes(bytes.clone()).expect("valid UTF-8");
    assert_eq!(text.as_str(), "héllo");
    assert_eq!(text.byte_len(), bytes.len());
    assert_eq!(text.len(), 5);
    // No copy: the str handle views the byte handle's backing.
    assert_eq!(text.as_str().as_ptr(), bytes.as_slice().as_ptr());

    let bad = RutBytesHandle::from(&[0xff, 0xfe][..]);
    let err: RutHandleError = RutStringHandle::from_bytes(bad).unwrap_err();
    assert!(!format!("{err}").is_empty());
}

#[derive(Debug)]
struct Tracked {
    value: i32,
    clones: Rc<Cell<usize>>,
}

impl Tracked {
    fn new(value: i32, clones: &Rc<Cell<usize>>) -> Tracked {
        Tracked {
            value,
            clones: Rc::clone(clones),
        }
    }
}

impl Clone for Tracked {
    fn clone(&self) -> Self {
        self.clones.set(self.clones.get() + 1);
        Tracked {
            value: self.value,
            clones: Rc::clone(&self.clones),
        }
    }
}

#[test]
fn array_handle_slice_is_zero_copy() {
    let clones = Rc::new(Cell::new(0usize));
    let items: Vec<Tracked> = (0..4).map(|v| Tracked::new(v, &clones)).collect();
    let arr = RutArrayHandle::from_vec(items);
    // Producer construction moves elements; it does not clone them.
    assert_eq!(clones.get(), 0);
    assert_eq!(arr.len(), 4);
    assert!(!arr.is_empty());

    let cloned = arr.clone();
    assert_eq!(clones.get(), 0);
    let sub = arr.slice(1, 3);
    assert_eq!(sub.len(), 2);
    assert_eq!(clones.get(), 0);
    assert_eq!(sub.get(0).expect("first").value, 1);
    assert_eq!(sub.get(1).expect("second").value, 2);
    // Bounds are relative to the slice, not the backing.
    assert!(sub.get(2).is_none());
    assert_eq!(clones.get(), 2);

    let values: Vec<i32> = sub.iter().map(|t| t.value).collect();
    assert_eq!(values, vec![1, 2]);
    assert_eq!(clones.get(), 4);

    let owned: Vec<i32> = sub.to_vec().iter().map(|t| t.value).collect();
    assert_eq!(owned, vec![1, 2]);
    drop(arr);
    drop(cloned);
    assert_eq!(
        sub.to_vec().iter().map(|t| t.value).collect::<Vec<_>>(),
        vec![1, 2]
    );
}

#[test]
fn array_handle_from_and_from_iter() {
    let arr: RutArrayHandle<i32> = vec![1, 2, 3].into();
    assert_eq!(arr.to_vec(), vec![1, 2, 3]);
    let arr: RutArrayHandle<i32> = (0..3).collect();
    assert_eq!(arr.to_vec(), vec![0, 1, 2]);
    let empty: RutArrayHandle<i32> = Vec::new().into();
    assert!(empty.is_empty());
    assert_eq!(empty.get(0), None);
    assert_eq!(empty.to_vec(), Vec::<i32>::new());
}

#[test]
fn array_handle_slice_panics_out_of_range() {
    let arr = RutArrayHandle::from_vec(vec![1, 2, 3]);
    assert!(std::panic::catch_unwind(|| arr.slice(0, 4)).is_err());
    assert!(std::panic::catch_unwind(|| arr.slice(2, 1)).is_err());
}

#[test]
fn map_handle_lookup_iteration_and_owned_exit() {
    let map = RutMapHandle::from_entries(vec![
        (RutStringHandle::from("a"), 1i32),
        (RutStringHandle::from("b"), 2),
        (RutStringHandle::from("c"), 3),
    ]);
    assert_eq!(map.len(), 3);
    assert!(!map.is_empty());
    assert!(map.contains_key(&RutStringHandle::from("a")));
    assert!(!map.contains_key(&RutStringHandle::from("z")));
    assert_eq!(map.get(&RutStringHandle::from("b")), Some(2));
    assert_eq!(map.get(&RutStringHandle::from("z")), None);

    let entries: Vec<(String, i32)> = map.iter().map(|(k, v)| (k.to_string(), v)).collect();
    assert_eq!(
        entries,
        vec![
            (String::from("a"), 1),
            (String::from("b"), 2),
            (String::from("c"), 3),
        ]
    );
    let owned = map.to_vec();
    assert_eq!(owned.len(), 3);
    assert_eq!(owned[1].0.as_str(), "b");
    assert_eq!(owned[1].1, 2);

    let cloned = map.clone();
    assert_eq!(cloned.len(), 3);
    assert_eq!(cloned.get(&RutStringHandle::from("c")), Some(3));

    // Int-keyed map from an iterator and from a Vec.
    let ints: RutMapHandle<i32, i32> = [(1, 10), (2, 20)].into_iter().collect();
    assert_eq!(ints.get(&2), Some(20));
    assert_eq!(ints.get(&3), None);
    let ints: RutMapHandle<i32, i32> = vec![(5, 50)].into();
    assert_eq!(ints.len(), 1);
    let empty: RutMapHandle<i32, i32> = Vec::new().into();
    assert!(empty.is_empty());
    assert_eq!(empty.get(&1), None);
    assert_eq!(empty.iter().count(), 0);
    assert!(empty.to_vec().is_empty());
}
