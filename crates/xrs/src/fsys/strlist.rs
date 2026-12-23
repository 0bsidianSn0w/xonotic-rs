// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2003-2006 Mathieu Olivier
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk) and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/filematch.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! stringlist_t, and sorting strings the way it does: by strcasecmp, equal ones in the order they came. (The C
//! uses qsort, which keeps that order with glibc's merge sort; elsewhere it is unspecified.)

use super::types::*;
use core::ffi::{c_char, c_int, CStr};

#[inline]
unsafe fn folded(s: *const c_char, i: usize) -> u8 {
    (*s.add(i) as u8).to_ascii_lowercase()
}

/// strcasecmp from the character `i` on (neither string ends before it)
unsafe fn compare_from(a: *const c_char, b: *const c_char, mut i: usize) -> core::cmp::Ordering {
    loop {
        let (x, y) = (folded(a, i), folded(b, i));
        if x != y || x == 0 {
            return x.cmp(&y);
        }
        i += 1;
    }
}

/// Stable sort by strcasecmp. Directory listings share long prefixes, so the sort goes by the 16 characters
/// after the common one, kept next to the pointer, and reads the strings again only if those are equal.
unsafe fn sort(strings: &mut [*mut c_char]) {
    let Some((&first, rest)) = strings.split_first() else { return };
    let mut common = libc_strlen(first);
    for &s in rest {
        common = (0..common).find(|&i| *s.add(i) != *first.add(i) && folded(s, i) != folded(first, i)).unwrap_or(common);
    }
    let mut keyed: Vec<(u128, *mut c_char)> = strings
        .iter()
        .map(|&s| {
            let mut key = [0u8; 16];
            for (i, k) in key.iter_mut().enumerate() {
                *k = folded(s, common + i);
                if *k == 0 {
                    break;
                }
            }
            (u128::from_be_bytes(key), s)
        })
        .collect();
    keyed.sort_by(|a, b| {
        a.0.cmp(&b.0).then_with(|| {
            if a.0 as u8 == 0 {
                core::cmp::Ordering::Equal // both ended
            } else {
                compare_from(a.1, b.1, common + 16)
            }
        })
    });
    for (s, k) in strings.iter_mut().zip(keyed) {
        *s = k.1;
    }
}

#[inline]
unsafe fn libc_strlen(s: *const c_char) -> usize {
    CStr::from_ptr(s).count_bytes()
}

/// stringlistsort: sorts, and with `uniq` moves the first of each group of equal strings to the front and returns
/// how many groups there are (the others are behind them)
pub(crate) unsafe fn sort_strings(strings: &mut [*mut c_char], uniq: bool) -> usize {
    sort(strings);
    if !uniq || strings.is_empty() {
        return strings.len();
    }
    let mut last = 0;
    for i in 1..strings.len() {
        if compare_from(strings[i], strings[last], 0).is_ne() {
            last += 1;
            strings.swap(i, last);
        }
    }
    last + 1
}

/// stringlistsort
///
/// # Safety
/// `list` valid, made by stringlistappend.
#[no_mangle]
pub unsafe extern "C" fn xrs_stringlist_sort(list: *mut StringList, uniq: bool) {
    let list = &mut *list;
    if list.numstrings < 1 {
        return;
    }
    let strings = core::slice::from_raw_parts_mut(list.strings, list.numstrings as usize);
    let kept = sort_strings(strings, uniq);
    for &s in &strings[kept..] {
        xrs_fs_free(s as _);
    }
    list.numstrings = kept as c_int;
}

/// stringlistappend: adds a copy of `text`
///
/// # Safety
/// `list` valid, `text` NUL-terminated.
#[no_mangle]
pub unsafe extern "C" fn xrs_stringlist_append(list: *mut StringList, text: *const c_char) {
    let list = &mut *list;
    if list.numstrings >= list.maxstrings {
        let old = list.strings;
        list.maxstrings += 4096;
        list.strings = xrs_fs_alloc(POOL_ZONE, list.maxstrings as usize * size_of::<*mut c_char>()) as _;
        if !old.is_null() {
            core::ptr::copy_nonoverlapping(old, list.strings, list.numstrings as usize);
            xrs_fs_free(old as _);
        }
    }
    let size = libc_strlen(text) + 1;
    let copy = xrs_fs_alloc(POOL_ZONE, size) as *mut c_char;
    core::ptr::copy_nonoverlapping(text, copy, size);
    *list.strings.add(list.numstrings as usize) = copy;
    list.numstrings += 1;
}

/// stringlistfreecontents: empties the list
///
/// # Safety
/// `list` valid.
#[no_mangle]
pub unsafe extern "C" fn xrs_stringlist_free(list: *mut StringList) {
    let list = &mut *list;
    for i in 0..list.numstrings.max(0) as usize {
        let s = *list.strings.add(i);
        if !s.is_null() {
            xrs_fs_free(s as _);
        }
    }
    if !list.strings.is_null() {
        xrs_fs_free(list.strings as _);
    }
    *list = StringList { maxstrings: 0, numstrings: 0, strings: core::ptr::null_mut() };
}

/// Strings in one block, each followed by a NUL, in the order they were added
#[derive(Default)]
pub(crate) struct Strings {
    bytes: Vec<u8>,
    starts: Vec<usize>,
}

impl Strings {
    pub fn push(&mut self, s: &[u8]) {
        self.starts.push(self.bytes.len());
        self.bytes.extend_from_slice(s);
        self.bytes.push(0);
    }
    pub fn len(&self) -> usize {
        self.starts.len()
    }
    pub fn clear(&mut self) {
        self.bytes.clear();
        self.starts.clear();
    }
    /// without the NUL
    pub fn get(&self, i: usize) -> &[u8] {
        let end = self.starts.get(i + 1).copied().unwrap_or(self.bytes.len());
        &self.bytes[self.starts[i]..end - 1]
    }
    /// C strings, valid until the next change
    pub fn pointers(&mut self) -> Vec<*mut c_char> {
        let base = self.bytes.as_mut_ptr();
        self.starts.iter().map(|&s| unsafe { base.add(s) as *mut c_char }).collect()
    }
}

/// Strings that are all different (as strcmp sees them), found again through a hash table
#[derive(Default)]
pub(crate) struct UniqueStrings {
    pub list: Strings,
    /// index + 1 into the list, 0 if free; a power of two, at most half full
    table: Vec<u32>,
}

impl UniqueStrings {
    fn slot(&self, s: &[u8]) -> usize {
        let mut h = 0xcbf29ce484222325u64;
        for w in s.chunks(8) {
            let mut b = [0u8; 8];
            b[..w.len()].copy_from_slice(w);
            h = (h ^ u64::from_le_bytes(b)).wrapping_mul(0x9e3779b97f4a7c15);
            h ^= h >> 32;
        }
        let mask = self.table.len() - 1;
        let mut i = h as usize & mask;
        while self.table[i] != 0 && self.list.get(self.table[i] as usize - 1) != s {
            i = (i + 1) & mask;
        }
        i
    }

    /// false if it was there already
    pub fn insert(&mut self, s: &[u8]) -> bool {
        if (self.list.len() + 1) * 2 > self.table.len() {
            self.table = vec![0; (self.table.len() * 2).max(256)];
            for i in 0..self.list.len() {
                let slot = self.slot(self.list.get(i));
                self.table[slot] = i as u32 + 1;
            }
        }
        let slot = self.slot(s);
        if self.table[slot] != 0 {
            return false;
        }
        self.list.push(s);
        self.table[slot] = self.list.len() as u32;
        true
    }
}
