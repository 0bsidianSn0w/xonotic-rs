// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2003-2006 Mathieu Olivier
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk) and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/fs.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! The file list of an archive: building it (FS_AddFileToPack for all files at once) and finding a name in it
//! (FS_FindFile).
//!
//! The list is sorted by strcasecmp, files with equal names in the order the archive has them, as inserting them
//! one by one did. The C then finds a name by binary search, so which of several equal names it takes depends on
//! where the steps of the search land. That is worked out here once per name when the list is built; the hash
//! table behind the list (in the same allocation, so it is freed with it) holds just those files.

use super::types::*;
use crate::sys::{Con_DPrintf, Con_Printf};
use core::cmp::Ordering;
use core::ffi::{c_char, c_int, CStr};
use core::ptr::null;

/// a file as the archive's directory describes it
pub(crate) struct Entry {
    /// where the name is in the directory data
    pub name: usize,
    /// without NUL, at most MAX_QPATH - 1
    pub name_len: u8,
    pub flags: c_int,
    pub offset: u32,
    pub packsize: u32,
    pub realsize: u32,
}

const WORDS: usize = MAX_QPATH / 8;

/// A to Z to lower case in all 8 bytes (what strcasecmp ignores in the C locale)
#[inline]
fn fold(w: u64) -> u64 {
    const ONES: u64 = 0x0101010101010101;
    let low = w & (0x7f * ONES);
    // the top bit of each byte: from 'A' on, and after 'Z'
    let from_a = low + (0x80 - b'A' as u64) * ONES;
    let after_z = low + (0x80 - b'Z' as u64 - 1) * ONES;
    w | (((from_a ^ after_z) & !w & (0x80 * ONES)) >> 2)
}

/// Where a hash starts. The address differs between runs where the system places programs at random, which makes
/// it hard to build an archive whose names all collide; no result depends on it.
#[inline]
fn hash_seed() -> u64 {
    static SEED: u8 = 0;
    &SEED as *const u8 as u64
}

/// hash of a name given as folded words
#[inline]
fn hash(words: &[u64]) -> u64 {
    let mut h = hash_seed();
    for &w in words {
        h = (h ^ w).wrapping_mul(0x9e3779b97f4a7c15);
        h ^= h >> 29;
    }
    h
}

/// The hash table's size for a list of `n` files. A slot is 0 (free) or a file index + 1 (17 bits) with 15 bits of
/// the hash above.
#[inline]
fn table_size(n: usize) -> usize {
    (n * 2).next_power_of_two()
}
const INDEX_BITS: u32 = 17;
pub(crate) const MAX_FILES_IN_PACK: usize = 65536;

#[inline]
fn slot_and_tag(h: u64, size: usize) -> (usize, u32) {
    ((h >> 40) as usize & (size - 1), ((h >> 20) as u32) << INDEX_BITS)
}

/// Which file of the equal ones `first..end` in a list of `n` a binary search looks at first
fn found_index(n: usize, first: usize, end: usize) -> usize {
    let (mut left, mut right) = (0, n);
    loop {
        // the C's right is inclusive: (left + right) / 2 with right - 1
        let middle = (left + right - 1) / 2;
        if middle < first {
            left = middle + 1;
        } else if middle >= end {
            right = middle;
        } else {
            return middle;
        }
    }
}

/// How many of the equal files `first..end` the binary search for the insertion point looks at (it goes on to the
/// right after each, and the C prints a message each time)
fn equal_probes(n: usize, first: usize, end: usize) -> u32 {
    let (mut left, mut right) = (0, n);
    let mut probes = 0;
    while left < right {
        let middle = (left + right - 1) / 2;
        if middle >= end {
            right = middle;
        } else {
            probes += (middle >= first) as u32;
            left = middle + 1;
        }
    }
    probes
}

/// the names of an archive, in order
struct Sorted {
    /// the first 16 characters (folded, big endian, so comparing numbers compares strings) and the entry's index
    order: Vec<(u128, u32)>,
    /// all names as folded big endian words, zero-padded
    words: Vec<u64>,
    /// where each entry's words start; one more for the end
    starts: Vec<u32>,
}

impl Sorted {
    fn new(names: &[u8], entries: &[Entry]) -> Sorted {
        let mut words = Vec::with_capacity(entries.len() * 5);
        let mut starts = Vec::with_capacity(entries.len() + 1);
        let mut order = Vec::with_capacity(entries.len());
        for (i, e) in entries.iter().enumerate() {
            let start = words.len();
            starts.push(start as u32);
            for chunk in names[e.name..e.name + e.name_len as usize].chunks(8) {
                let mut b = [0u8; 8];
                b[..chunk.len()].copy_from_slice(chunk);
                words.push(fold(u64::from_be_bytes(b)));
            }
            let word = |k: usize| words.get(start + k).copied().unwrap_or(0) as u128;
            order.push(((word(0) << 64) | word(1), i as u32));
        }
        starts.push(words.len() as u32);
        let mut s = Sorted { order: Vec::new(), words, starts };
        // stable: equal names stay in the archive's order
        order.sort_by(|a, b| s.compare(a, b));
        s.order = order;
        s
    }

    fn words(&self, entry: u32) -> &[u64] {
        &self.words[self.starts[entry as usize] as usize..self.starts[entry as usize + 1] as usize]
    }

    /// names have no zeros inside, so a longer one that starts with a shorter one comes after it here too
    #[inline]
    fn compare(&self, a: &(u128, u32), b: &(u128, u32)) -> Ordering {
        a.0.cmp(&b.0).then_with(|| self.words(a.1).get(2..).unwrap_or(&[]).cmp(self.words(b.1).get(2..).unwrap_or(&[])))
    }

    /// calls `f` with the first and one past the last position of each group of equal names
    fn groups(&self, mut f: impl FnMut(usize, usize)) {
        let mut first = 0;
        for i in 1..=self.order.len() {
            if i == self.order.len() || self.compare(&self.order[first], &self.order[i]).is_ne() {
                f(first, i);
                first = i;
            }
        }
    }
}

/// The C's messages about files that are in the archive several times: in the archive's order, one for each equal
/// name the binary search met when the file was inserted.
unsafe fn report_duplicates(sorted: &Sorted, names: &[u8], entries: &[Entry], filename: *const c_char) {
    let n = entries.len();
    if !sorted.order.windows(2).any(|w| sorted.compare(&w[0], &w[1]).is_eq()) {
        return;
    }
    // for each entry its position, and that of the first with the same name
    let mut place = vec![(0u32, 0u32); n];
    sorted.groups(|first, end| {
        for i in first..end {
            place[sorted.order[i].1 as usize] = (i as u32, first as u32);
        }
    });
    // how many of the entries before this one are sorted before a position: a Fenwick tree
    let mut tree = vec![0u32; n + 1];
    for (i, &(position, first)) in place.iter().enumerate() {
        let equal = (position - first) as usize;
        if equal > 0 {
            let mut before = 0;
            let mut k = first as usize;
            while k > 0 {
                before += tree[k] as usize;
                k &= k - 1;
            }
            let e = &entries[i];
            for _ in 0..equal_probes(i, before, before + equal) {
                Con_Printf(c"Package %s contains the file %.*s several times\n".as_ptr(), filename, e.name_len as c_int, names.as_ptr().add(e.name));
            }
        }
        let mut k = position as usize + 1;
        while k <= n {
            tree[k] += 1;
            k += k & k.wrapping_neg();
        }
    }
}

/// Sorts the files and gives them to the pack, with the hash table behind them. `complete` is false if the archive
/// turned out broken after these files: then only the messages matter.
pub(crate) unsafe fn build(pack: *mut Pack, names: &[u8], entries: &[Entry], complete: bool) {
    let n = entries.len();
    assert!(n <= MAX_FILES_IN_PACK);
    let sorted = Sorted::new(names, entries);
    report_duplicates(&sorted, names, entries, (*pack).filename.as_ptr() as _);
    if !complete || n == 0 {
        return;
    }
    let size = table_size(n);
    let files = xrs_fs_alloc(POOL_FS, n * size_of::<PackFile>() + size * 4) as *mut PackFile;
    (*pack).files = files;
    (*pack).numfiles = n as c_int;
    // the allocation is zeroed, so the names are terminated and padded with zeros
    for (f, &(_, i)) in core::slice::from_raw_parts_mut(files, n).iter_mut().zip(&sorted.order) {
        let e = &entries[i as usize];
        let len = e.name_len as usize;
        f.name[..len].copy_from_slice(&names[e.name..e.name + len]);
        f.flags = e.flags;
        f.offset = e.offset as i64;
        f.packsize = e.packsize as i64;
        f.realsize = e.realsize as i64;
    }
    let table = core::slice::from_raw_parts_mut(files.add(n) as *mut u32, size);
    sorted.groups(|first, end| {
        let index = if end - first == 1 { first } else { found_index(n, first, end) };
        let (mut slot, tag) = slot_and_tag(hash(sorted.words(sorted.order[first].1)), size);
        while table[slot] != 0 {
            slot = (slot + 1) & (size - 1);
        }
        table[slot] = tag | (index as u32 + 1);
    });
}

/// a name to look up, folded and hashed once for all archives
pub(crate) struct Query {
    words: [u64; WORDS],
    /// how many of the words are used
    count: usize,
    len: usize,
    hash: u64,
}

impl Query {
    /// None if the name is too long to be in an archive
    pub fn new(name: &[u8]) -> Option<Query> {
        if name.len() >= MAX_QPATH {
            return None;
        }
        let mut bytes = [0u8; MAX_QPATH];
        bytes[..name.len()].copy_from_slice(name);
        let count = name.len().div_ceil(8);
        let mut words = [0u64; WORDS];
        for (w, b) in words[..count].iter_mut().zip(bytes.chunks_exact(8)) {
            *w = fold(u64::from_be_bytes(b.try_into().unwrap()));
        }
        Some(Query { hash: hash(&words[..count]), words, count, len: name.len() })
    }

    #[inline]
    fn is(&self, name: &[u8; MAX_QPATH]) -> bool {
        name[self.len] == 0
            && self.words[..self.count].iter().zip(name.chunks_exact(8)).all(|(&w, b)| fold(u64::from_be_bytes(b.try_into().unwrap())) == w)
    }

    /// the index the C's binary search would return
    ///
    /// # Safety
    /// `pack` has a list made by `build` or none.
    pub unsafe fn find(&self, pack: &Pack) -> Option<usize> {
        if pack.numfiles <= 0 || pack.files.is_null() {
            return None;
        }
        let n = pack.numfiles as usize;
        let size = table_size(n);
        let table = pack.files.add(n) as *const u32;
        let (mut slot, tag) = slot_and_tag(self.hash, size);
        loop {
            let v = *table.add(slot);
            if v == 0 {
                return None; // always reached: at least half of the slots are free
            }
            let index = (v & ((1 << INDEX_BITS) - 1)) as usize - 1;
            if v >> INDEX_BITS == tag >> INDEX_BITS && self.is(&(*pack.files.add(index)).name) {
                return Some(index);
            }
            slot = (slot + 1) & (size - 1);
        }
    }
}

/// The binary search of FS_IsRegisteredQuakePack: the file's index, or -1
///
/// # Safety
/// `pack` made by xrs_fs_loadpk3 or xrs_fs_loadpak, `name` NUL-terminated.
#[no_mangle]
pub unsafe extern "C" fn xrs_fs_findinpack(pack: *const Pack, name: *const c_char) -> c_int {
    Query::new(CStr::from_ptr(name).to_bytes()).and_then(|q| q.find(&*pack)).map_or(-1, |i| i as c_int)
}

/// FS_FindFile: the first element of the search path that has the file, or null. `index` gets its index in the
/// archive (-1 outside), `canonicalname` the name as the archive writes it (`name` itself outside).
/// `mark_deletions`: an empty file in an archive ends the search. `verbose`: tell the console.
///
/// # Safety
/// `paths` a valid search path whose packs are virtual or come from xrs_fs_loadpk3 / xrs_fs_loadpak, `name`
/// NUL-terminated, `index` and `canonicalname` null or valid.
#[no_mangle]
pub unsafe extern "C" fn xrs_fs_findfile(paths: *mut SearchPath, name: *const c_char, index: *mut c_int, canonicalname: *mut *const c_char, mark_deletions: bool, verbose: bool) -> *mut SearchPath {
    let result = |path: *mut SearchPath, i: c_int, canonical: *const c_char| {
        if !index.is_null() {
            *index = i;
        }
        if !canonicalname.is_null() {
            *canonicalname = canonical;
        }
        path
    };
    let bytes = CStr::from_ptr(name).to_bytes();
    let query = Query::new(bytes);
    let mut path = paths;
    while !path.is_null() {
        let search = &*path;
        if !search.pack.is_null() && !(*search.pack).vpack {
            let pack = &*search.pack;
            if let Some(i) = query.as_ref().and_then(|q| q.find(pack)) {
                let file = &*pack.files.add(i);
                if mark_deletions && file.realsize == 0 {
                    if verbose {
                        Con_DPrintf(c"FS_FindFile: %s is marked as deleted\n".as_ptr(), name);
                    }
                    return result(core::ptr::null_mut(), -1, null());
                }
                if verbose {
                    Con_DPrintf(c"FS_FindFile: %s in %s\n".as_ptr(), file.name.as_ptr(), pack.filename.as_ptr());
                }
                return result(path, i as c_int, file.name.as_ptr() as _);
            }
        } else {
            let dir = until_nul(&search.filename);
            // a path that doesn't fit names no file (the C looked for the cut-off one)
            if dir.len() + bytes.len() < MAX_OSPATH {
                let mut netpath = core::mem::MaybeUninit::<[u8; MAX_OSPATH]>::uninit();
                let p = netpath.as_mut_ptr() as *mut u8;
                core::ptr::copy_nonoverlapping(dir.as_ptr(), p, dir.len());
                core::ptr::copy_nonoverlapping(bytes.as_ptr(), p.add(dir.len()), bytes.len());
                *p.add(dir.len() + bytes.len()) = 0;
                if FS_SysFileExists(p as _) {
                    if verbose {
                        Con_DPrintf(c"FS_FindFile: %s\n".as_ptr(), p);
                    }
                    return result(path, -1, name);
                }
            }
        }
        path = search.next;
    }
    if verbose {
        Con_DPrintf(c"FS_FindFile: can't find %s\n".as_ptr(), name);
    }
    result(core::ptr::null_mut(), -1, null())
}
