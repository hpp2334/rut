//! Allocator-aware runtime containers: every container takes an explicit
//! allocator-api2 `Allocator` (the runtime's `HeapAlloc`) and every
//! allocation failure is a direct terminal `OutOfMemory` trap.

use aa::{Allocator, Layout};
use allocator_api2::alloc as aa;
use core::cmp::Ordering;
use core::mem::ManuallyDrop;
use core::ops::{Deref, DerefMut, Index, IndexMut};
use core::ptr::{self, NonNull};
use core::slice::SliceIndex;

use super::heap::{self, HeapAlloc};

fn array_layout<T>(cap: usize) -> Layout {
    match Layout::array::<T>(cap) {
        Ok(layout) => layout,
        Err(_) => heap::oom(),
    }
}

fn alloc_array<T, A: Allocator>(alloc: &A, cap: usize) -> NonNull<T> {
    if cap == 0 || core::mem::size_of::<T>() == 0 {
        return NonNull::dangling();
    }
    let layout = array_layout::<T>(cap);
    let block = match alloc.allocate(layout) {
        Ok(block) => block,
        Err(_) => heap::oom(),
    };
    block.cast()
}

fn dealloc_array<T, A: Allocator>(alloc: &A, ptr: NonNull<T>, cap: usize) {
    if cap == 0 || core::mem::size_of::<T>() == 0 {
        return;
    }
    let layout = array_layout::<T>(cap);
    unsafe { alloc.deallocate(ptr.cast::<u8>(), layout) };
}

// ---- RVec ----

pub struct RVec<T, A: Allocator = HeapAlloc> {
    ptr: NonNull<T>,
    len: usize,
    cap: usize,
    alloc: A,
}

impl<T, A: Allocator> RVec<T, A> {
    pub fn new_in(alloc: A) -> RVec<T, A> {
        RVec {
            ptr: NonNull::dangling(),
            len: 0,
            cap: if core::mem::size_of::<T>() == 0 {
                usize::MAX
            } else {
                0
            },
            alloc,
        }
    }

    pub fn with_capacity_in(cap: usize, alloc: A) -> RVec<T, A> {
        if core::mem::size_of::<T>() == 0 {
            return RVec::new_in(alloc);
        }
        let ptr = alloc_array::<T, A>(&alloc, cap);
        RVec {
            ptr,
            len: 0,
            cap,
            alloc,
        }
    }

    pub fn allocator(&self) -> &A {
        &self.alloc
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn capacity(&self) -> usize {
        self.cap
    }

    pub fn as_slice(&self) -> &[T] {
        unsafe { core::slice::from_raw_parts(self.ptr.as_ptr(), self.len) }
    }

    pub fn as_mut_slice(&mut self) -> &mut [T] {
        unsafe { core::slice::from_raw_parts_mut(self.ptr.as_ptr(), self.len) }
    }

    pub fn get(&self, index: usize) -> Option<&T> {
        self.as_slice().get(index)
    }

    pub fn get_mut(&mut self, index: usize) -> Option<&mut T> {
        self.as_mut_slice().get_mut(index)
    }

    pub fn iter(&self) -> core::slice::Iter<'_, T> {
        self.as_slice().iter()
    }

    pub fn iter_mut(&mut self) -> core::slice::IterMut<'_, T> {
        self.as_mut_slice().iter_mut()
    }

    fn grow_to(&mut self, new_cap: usize) {
        if core::mem::size_of::<T>() == 0 {
            return;
        }
        let new_layout = array_layout::<T>(new_cap);
        let new_ptr: NonNull<T> = if self.cap == 0 {
            match self.alloc.allocate(new_layout) {
                Ok(block) => block.cast(),
                Err(_) => heap::oom(),
            }
        } else {
            let old_layout = array_layout::<T>(self.cap);
            match unsafe {
                self.alloc
                    .grow(self.ptr.cast::<u8>(), old_layout, new_layout)
            } {
                Ok(block) => block.cast(),
                Err(_) => heap::oom(),
            }
        };
        self.ptr = new_ptr;
        self.cap = new_cap;
    }

    pub fn reserve(&mut self, additional: usize) {
        if core::mem::size_of::<T>() == 0 {
            return;
        }
        let required = match self.len.checked_add(additional) {
            Some(n) => n,
            None => heap::oom(),
        };
        if required <= self.cap {
            return;
        }
        let mut new_cap = if self.cap == 0 {
            4
        } else {
            self.cap.saturating_mul(2)
        };
        if new_cap < required {
            new_cap = required;
        }
        self.grow_to(new_cap);
    }

    pub fn push(&mut self, value: T) {
        self.reserve(1);
        unsafe {
            ptr::write(self.ptr.as_ptr().add(self.len), value);
        }
        self.len += 1;
    }

    pub fn pop(&mut self) -> Option<T> {
        if self.len == 0 {
            return None;
        }
        self.len -= 1;
        Some(unsafe { ptr::read(self.ptr.as_ptr().add(self.len)) })
    }

    pub fn insert(&mut self, index: usize, value: T) {
        assert!(index <= self.len, "insert index out of bounds");
        self.reserve(1);
        unsafe {
            let at = self.ptr.as_ptr().add(index);
            if index < self.len {
                ptr::copy(at, at.add(1), self.len - index);
            }
            ptr::write(at, value);
        }
        self.len += 1;
    }

    pub fn remove(&mut self, index: usize) -> T {
        assert!(index < self.len, "remove index out of bounds");
        let value = unsafe { ptr::read(self.ptr.as_ptr().add(index)) };
        unsafe {
            let at = self.ptr.as_ptr().add(index);
            if index + 1 < self.len {
                ptr::copy(at.add(1), at, self.len - index - 1);
            }
        }
        self.len -= 1;
        value
    }

    pub fn clear(&mut self) {
        for i in 0..self.len {
            unsafe { ptr::drop_in_place(self.ptr.as_ptr().add(i)) };
        }
        self.len = 0;
    }

    pub fn truncate(&mut self, new_len: usize) {
        if new_len >= self.len {
            return;
        }
        for i in new_len..self.len {
            unsafe { ptr::drop_in_place(self.ptr.as_ptr().add(i)) };
        }
        self.len = new_len;
    }

    pub fn resize(&mut self, new_len: usize, value: T)
    where
        T: Clone,
    {
        if new_len < self.len {
            self.truncate(new_len);
            return;
        }
        self.reserve(new_len - self.len);
        while self.len < new_len {
            self.push(value.clone());
        }
    }

    pub fn retain<F: FnMut(&T) -> bool>(&mut self, mut f: F) {
        let len = self.len;
        let mut write = 0usize;
        for read in 0..len {
            unsafe {
                let at = self.ptr.as_ptr().add(read);
                if f(&*at) {
                    if write != read {
                        ptr::copy_nonoverlapping(at, self.ptr.as_ptr().add(write), 1);
                    }
                    write += 1;
                } else {
                    ptr::drop_in_place(at);
                }
            }
        }
        self.len = write;
    }

    pub fn extend_from_slice(&mut self, other: &[T])
    where
        T: Copy,
    {
        if other.is_empty() {
            return;
        }
        self.reserve(other.len());
        unsafe {
            ptr::copy_nonoverlapping(other.as_ptr(), self.ptr.as_ptr().add(self.len), other.len());
        }
        self.len += other.len();
    }

    pub fn sort_by<F>(&mut self, compare: F)
    where
        F: FnMut(&T, &T) -> Ordering,
    {
        self.as_mut_slice().sort_unstable_by(compare);
    }
}

impl<T: Clone, A: Allocator + Clone> Clone for RVec<T, A> {
    fn clone(&self) -> RVec<T, A> {
        let mut out = RVec::with_capacity_in(self.len, self.alloc.clone());
        for item in self.as_slice() {
            out.push(item.clone());
        }
        out
    }
}

impl<T, A: Allocator> Drop for RVec<T, A> {
    fn drop(&mut self) {
        for i in 0..self.len {
            unsafe { ptr::drop_in_place(self.ptr.as_ptr().add(i)) };
        }
        dealloc_array::<T, A>(&self.alloc, self.ptr, self.cap);
    }
}

impl<T, A: Allocator> Deref for RVec<T, A> {
    type Target = [T];
    fn deref(&self) -> &[T] {
        self.as_slice()
    }
}

impl<T, A: Allocator> DerefMut for RVec<T, A> {
    fn deref_mut(&mut self) -> &mut [T] {
        self.as_mut_slice()
    }
}

impl<T, A: Allocator, I: SliceIndex<[T]>> Index<I> for RVec<T, A> {
    type Output = I::Output;
    fn index(&self, index: I) -> &I::Output {
        &self.as_slice()[index]
    }
}

impl<T, A: Allocator, I: SliceIndex<[T]>> IndexMut<I> for RVec<T, A> {
    fn index_mut(&mut self, index: I) -> &mut I::Output {
        &mut self.as_mut_slice()[index]
    }
}

pub struct RVecIntoIter<T, A: Allocator = HeapAlloc> {
    vec: RVec<T, A>,
    start: usize,
}

impl<T, A: Allocator> Iterator for RVecIntoIter<T, A> {
    type Item = T;
    fn next(&mut self) -> Option<T> {
        if self.start >= self.vec.len {
            return None;
        }
        let value = unsafe { ptr::read(self.vec.ptr.as_ptr().add(self.start)) };
        self.start += 1;
        Some(value)
    }
    fn size_hint(&self) -> (usize, Option<usize>) {
        let n = self.vec.len - self.start;
        (n, Some(n))
    }
}

impl<T, A: Allocator> ExactSizeIterator for RVecIntoIter<T, A> {}

impl<T, A: Allocator> Drop for RVecIntoIter<T, A> {
    fn drop(&mut self) {
        for i in self.start..self.vec.len {
            unsafe { ptr::drop_in_place(self.vec.ptr.as_ptr().add(i)) };
        }
        self.vec.len = 0;
    }
}

impl<T, A: Allocator> IntoIterator for RVec<T, A> {
    type Item = T;
    type IntoIter = RVecIntoIter<T, A>;
    fn into_iter(self) -> RVecIntoIter<T, A> {
        RVecIntoIter {
            vec: self,
            start: 0,
        }
    }
}

impl<'a, T, A: Allocator> IntoIterator for &'a RVec<T, A> {
    type Item = &'a T;
    type IntoIter = core::slice::Iter<'a, T>;
    fn into_iter(self) -> core::slice::Iter<'a, T> {
        self.as_slice().iter()
    }
}

impl<'a, T, A: Allocator> IntoIterator for &'a mut RVec<T, A> {
    type Item = &'a mut T;
    type IntoIter = core::slice::IterMut<'a, T>;
    fn into_iter(self) -> core::slice::IterMut<'a, T> {
        self.as_mut_slice().iter_mut()
    }
}

// ---- RBox ----

pub struct RBox<T, A: Allocator = HeapAlloc> {
    ptr: NonNull<T>,
    alloc: A,
}

impl<T, A: Allocator> RBox<T, A> {
    pub fn new_in(value: T, alloc: A) -> RBox<T, A> {
        let ptr: NonNull<T> = if core::mem::size_of::<T>() == 0 {
            NonNull::dangling()
        } else {
            let layout = Layout::new::<T>();
            let block = match alloc.allocate(layout) {
                Ok(block) => block,
                Err(_) => heap::oom(),
            };
            block.cast()
        };
        unsafe { ptr::write(ptr.as_ptr(), value) };
        RBox { ptr, alloc }
    }

    pub fn into_inner(self) -> T {
        let this = ManuallyDrop::new(self);
        let value = unsafe { ptr::read(this.ptr.as_ptr()) };
        if core::mem::size_of::<T>() != 0 {
            let layout = Layout::new::<T>();
            unsafe { this.alloc.deallocate(this.ptr.cast::<u8>(), layout) };
        }
        let alloc = unsafe { ptr::read(&this.alloc) };
        drop(alloc);
        value
    }
}

impl<T, A: Allocator> Drop for RBox<T, A> {
    fn drop(&mut self) {
        unsafe { ptr::drop_in_place(self.ptr.as_ptr()) };
        if core::mem::size_of::<T>() != 0 {
            let layout = Layout::new::<T>();
            unsafe { self.alloc.deallocate(self.ptr.cast::<u8>(), layout) };
        }
    }
}

impl<T, A: Allocator> Deref for RBox<T, A> {
    type Target = T;
    fn deref(&self) -> &T {
        unsafe { &*self.ptr.as_ptr() }
    }
}

impl<T, A: Allocator> DerefMut for RBox<T, A> {
    fn deref_mut(&mut self) -> &mut T {
        unsafe { &mut *self.ptr.as_ptr() }
    }
}

// ---- RString ----

pub struct RString<A: Allocator = HeapAlloc> {
    bytes: RVec<u8, A>,
}

impl<A: Allocator> RString<A> {
    pub fn new_in(alloc: A) -> RString<A> {
        RString {
            bytes: RVec::new_in(alloc),
        }
    }

    pub fn from_str_in(s: &str, alloc: A) -> RString<A> {
        let mut out = RString::new_in(alloc);
        out.push_str(s);
        out
    }

    pub fn from_utf8_lossy_in(input: &[u8], alloc: A) -> RString<A> {
        let mut out = RString::new_in(alloc);
        let mut rest = input;
        while !rest.is_empty() {
            match core::str::from_utf8(rest) {
                Ok(s) => {
                    out.push_str(s);
                    break;
                }
                Err(err) => {
                    let valid = err.valid_up_to();
                    if valid > 0 {
                        let s = unsafe { core::str::from_utf8_unchecked(&rest[..valid]) };
                        out.push_str(s);
                    }
                    out.push('\u{FFFD}');
                    match err.error_len() {
                        Some(n) => rest = &rest[valid + n..],
                        None => break,
                    }
                }
            }
        }
        out
    }

    #[allow(dead_code)] // container API surface required by the container law
    pub fn len(&self) -> usize {
        self.bytes.len()
    }

    #[allow(dead_code)] // container API surface required by the container law
    pub fn is_empty(&self) -> bool {
        self.bytes.is_empty()
    }

    pub fn as_bytes(&self) -> &[u8] {
        self.bytes.as_slice()
    }

    pub fn as_str(&self) -> &str {
        unsafe { core::str::from_utf8_unchecked(self.bytes.as_slice()) }
    }

    #[allow(dead_code)] // container API surface required by the container law
    pub fn clear(&mut self) {
        self.bytes.clear();
    }

    pub fn push(&mut self, c: char) {
        let mut buf = [0u8; 4];
        let s = c.encode_utf8(&mut buf);
        self.push_str(s);
    }

    pub fn push_str(&mut self, s: &str) {
        self.bytes.extend_from_slice(s.as_bytes());
    }

    #[allow(dead_code)] // container API surface required by the container law
    pub fn push_bytes(&mut self, bytes: &[u8]) {
        self.bytes.extend_from_slice(bytes);
    }
}

impl<A: Allocator> Deref for RString<A> {
    type Target = str;
    fn deref(&self) -> &str {
        self.as_str()
    }
}

// ---- RQueue ----

pub struct RQueue<T, A: Allocator = HeapAlloc> {
    slots: RVec<Option<T>, A>,
    head: usize,
    len: usize,
}

impl<T, A: Allocator + Clone> RQueue<T, A> {
    pub fn new_in(alloc: A) -> RQueue<T, A> {
        RQueue {
            slots: RVec::new_in(alloc),
            head: 0,
            len: 0,
        }
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    fn grow(&mut self) {
        let old_cap = self.slots.len();
        let new_cap = if old_cap == 0 {
            4
        } else {
            match old_cap.checked_mul(2) {
                Some(cap) => cap,
                None => heap::oom(),
            }
        };
        let alloc = self.slots.allocator().clone();
        let mut new_slots = RVec::new_in(alloc);
        for _ in 0..new_cap {
            new_slots.push(None);
        }
        for i in 0..self.len {
            let pos = (self.head + i) % old_cap;
            let value = self.slots[pos].take();
            new_slots[i] = value;
        }
        self.slots = new_slots;
        self.head = 0;
    }

    pub fn push_back(&mut self, value: T) {
        if self.len == self.slots.len() {
            self.grow();
        }
        let cap = self.slots.len();
        let pos = (self.head + self.len) % cap;
        self.slots[pos] = Some(value);
        self.len += 1;
    }

    pub fn pop_front(&mut self) -> Option<T> {
        if self.len == 0 {
            return None;
        }
        let cap = self.slots.len();
        let value = self.slots[self.head].take();
        self.head = (self.head + 1) % cap;
        self.len -= 1;
        if self.len == 0 {
            self.head = 0;
        }
        value
    }

    pub fn clear(&mut self) {
        let cap = self.slots.len();
        if cap != 0 {
            for i in 0..self.len {
                let pos = (self.head + i) % cap;
                self.slots[pos].take();
            }
        }
        self.head = 0;
        self.len = 0;
    }

    pub fn retain<F: FnMut(&T) -> bool>(&mut self, mut f: F) {
        let alloc = self.slots.allocator().clone();
        let mut kept: RVec<T, A> = RVec::new_in(alloc);
        while let Some(value) = self.pop_front() {
            if f(&value) {
                kept.push(value);
            }
        }
        self.clear();
        for value in kept {
            self.push_back(value);
        }
    }

    pub fn iter(&self) -> RQueueIter<'_, T, A> {
        RQueueIter {
            queue: self,
            idx: 0,
        }
    }
}

pub struct RQueueIter<'a, T, A: Allocator = HeapAlloc> {
    queue: &'a RQueue<T, A>,
    idx: usize,
}

impl<'a, T, A: Allocator> Iterator for RQueueIter<'a, T, A> {
    type Item = &'a T;
    fn next(&mut self) -> Option<&'a T> {
        if self.idx >= self.queue.len {
            return None;
        }
        let cap = self.queue.slots.len();
        let pos = (self.queue.head + self.idx) % cap;
        self.idx += 1;
        self.queue.slots.as_slice()[pos].as_ref()
    }
}

impl<'a, T, A: Allocator + Clone> IntoIterator for &'a RQueue<T, A> {
    type Item = &'a T;
    type IntoIter = RQueueIter<'a, T, A>;
    fn into_iter(self) -> RQueueIter<'a, T, A> {
        self.iter()
    }
}

// ---- RSortedMap ----

pub struct RSortedMap<K: Ord, V, A: Allocator = HeapAlloc> {
    entries: RVec<(K, V), A>,
}

impl<K: Ord, V, A: Allocator> RSortedMap<K, V, A> {
    pub fn new_in(alloc: A) -> RSortedMap<K, V, A> {
        RSortedMap {
            entries: RVec::new_in(alloc),
        }
    }

    fn search(&self, key: &K) -> Result<usize, usize> {
        self.entries
            .as_slice()
            .binary_search_by(|(k, _)| k.cmp(key))
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn insert(&mut self, key: K, value: V) -> Option<V> {
        match self.search(&key) {
            Ok(index) => Some(core::mem::replace(&mut self.entries[index].1, value)),
            Err(index) => {
                self.entries.insert(index, (key, value));
                None
            }
        }
    }

    pub fn get(&self, key: &K) -> Option<&V> {
        let index = self.search(key).ok()?;
        Some(&self.entries[index].1)
    }

    pub fn get_mut(&mut self, key: &K) -> Option<&mut V> {
        let index = self.search(key).ok()?;
        Some(&mut self.entries[index].1)
    }

    pub fn contains_key(&self, key: &K) -> bool {
        self.search(key).is_ok()
    }

    pub fn remove(&mut self, key: &K) -> Option<V> {
        let index = self.search(key).ok()?;
        let (_key, value) = self.entries.remove(index);
        Some(value)
    }

    pub fn iter(&self) -> core::slice::Iter<'_, (K, V)> {
        self.entries.iter()
    }

    pub fn iter_mut(&mut self) -> core::slice::IterMut<'_, (K, V)> {
        self.entries.iter_mut()
    }

    pub fn keys(&self) -> impl Iterator<Item = &K> {
        self.entries.iter().map(|(key, _)| key)
    }
}

impl<K: Ord, V, A: Allocator + Clone> RSortedMap<K, V, A> {
    pub fn retain<F: FnMut(&K, &mut V) -> bool>(&mut self, mut f: F) {
        let alloc = self.entries.allocator().clone();
        let old = core::mem::replace(&mut self.entries, RVec::new_in(alloc));
        for (key, mut value) in old {
            if f(&key, &mut value) {
                self.entries.push((key, value));
            }
        }
    }
}

impl<'a, K: Ord, V, A: Allocator> IntoIterator for &'a RSortedMap<K, V, A> {
    type Item = &'a (K, V);
    type IntoIter = core::slice::Iter<'a, (K, V)>;
    fn into_iter(self) -> core::slice::Iter<'a, (K, V)> {
        self.iter()
    }
}
