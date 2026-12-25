// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2003-2006 Mathieu Olivier
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk) and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/fs.c (FS_Search) of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! FS_Search: all files of the search path that match a pattern.
//!
//! In archives the C matched every file name and each of its parent directories. Two things save most of that:
//! the files are sorted, so those that start with the pattern's text before its first wildcard are next to each
//! other; and wildcards don't match separators, so only the parent with as many of them as the pattern can match.

use super::pattern::{is_path_separator, matches_path};
use super::strlist::{sort_strings, xrs_stringlist_free, Strings, UniqueStrings};
use super::types::*;
use super::engine::Con_Printf;
use core::cmp::Ordering;
use core::ffi::{c_char, c_int, CStr};
use core::ptr::null_mut;

/// compares the start of `name` (up to `prefix`'s length) with `prefix`, ignoring case
fn compare_prefix(name: &[u8; MAX_QPATH], prefix: &[u8]) -> Ordering {
    // prefix has no zeros, so the comparison is over at the name's end if not before
    for (a, b) in name.iter().zip(prefix) {
        let o = a.to_ascii_lowercase().cmp(&b.to_ascii_lowercase());
        if o.is_ne() {
            return o;
        }
    }
    Ordering::Equal
}

/// the files of an archive, and their parent directories
unsafe fn search_pack(pack: &Pack, pattern: &[u8], verbose: bool, results: &mut UniqueStrings) {
    if pack.numfiles <= 0 {
        return;
    }
    let files = core::slice::from_raw_parts(pack.files, pack.numfiles as usize);
    let fixed = &pattern[..pattern.iter().position(|&c| matches!(c, b'*' | b'?')).unwrap_or(pattern.len())];
    let depth = pattern.iter().filter(|&&c| is_path_separator(c)).count();
    let first = files.partition_point(|f| compare_prefix(&f.name, fixed).is_lt());
    for f in files[first..].iter().take_while(|f| compare_prefix(&f.name, fixed).is_eq()) {
        // the name up to its end or the separator that is one too many
        let mut separators = 0;
        let mut end = 0;
        while end < MAX_QPATH && f.name[end] != 0 {
            if is_path_separator(f.name[end]) {
                if separators == depth {
                    break;
                }
                separators += 1;
            }
            end += 1;
        }
        let name = &f.name[..end];
        if separators == depth && end > 0 && matches_path(name, pattern) && results.insert(name) && verbose {
            let mut copy = [0u8; MAX_QPATH];
            copy[..end].copy_from_slice(name);
            Con_Printf(c"SearchPackFile: %s : %s\n".as_ptr(), pack.filename.as_ptr(), copy.as_ptr());
        }
    }
}

/// A directory: lists the subdirectories that match the pattern up to its first wildcard, in those the ones that
/// match up to the next, and so on.
unsafe fn search_directory(base: *const c_char, pattern: &[u8], verbose: bool, results: &mut UniqueStrings) {
    let mut matched = Strings::default();
    matched.push(b"");
    let mut start = 0;
    while start < pattern.len() && matched.len() > 0 {
        // the path element with the next wildcard ends at `next`
        let next = pattern[start..]
            .iter()
            .position(|&c| matches!(c, b'*' | b'?'))
            .and_then(|w| pattern[start + w..].iter().position(|&c| c == b'/').map(|s| start + w + s))
            .unwrap_or(pattern.len());
        if next >= MAX_OSPATH {
            return; // no file has a name that long
        }
        let subpattern = &pattern[..next];
        // what is between the directories found so far and that element
        let element = subpattern.iter().rposition(|&c| c == b'/').map_or(0, |i| i + 1).max(start);
        let subpath = &pattern[start..element];

        let mut found = StringList { maxstrings: 0, numstrings: 0, strings: null_mut() };
        for i in 0..matched.len() {
            let dir = matched.get(i);
            let mut path = [0u8; MAX_OSPATH];
            if dir.len() + subpath.len() < MAX_OSPATH {
                path[..dir.len()].copy_from_slice(dir);
                path[dir.len()..dir.len() + subpath.len()].copy_from_slice(subpath);
                listdirectory(&mut found, base, path.as_ptr() as _);
            }
        }
        matched.clear();
        for i in 0..found.numstrings.max(0) as usize {
            let entry = CStr::from_ptr(*found.strings.add(i)).to_bytes();
            if matches_path(entry, subpattern) {
                matched.push(entry);
            }
        }
        xrs_stringlist_free(&mut found);
        start = next;
    }
    for i in 0..matched.len() {
        let name = matched.get(i);
        if matches_path(name, pattern) && results.insert(name) && verbose {
            // the list keeps a NUL behind each string
            Con_Printf(c"SearchDirFile: %s\n".as_ptr(), name.as_ptr());
        }
    }
}

/// FS_Search: the matching files, sorted, of names that differ only in case the first found. Null if there are
/// none. `packfile`: only this archive (by short name), or null.
///
/// # Safety
/// `paths` a valid search path as for xrs_fs_findfile, `pattern` NUL-terminated, `packfile` null or NUL-terminated.
#[no_mangle]
pub unsafe extern "C" fn xrs_fs_search(paths: *const SearchPath, pattern: *const c_char, packfile: *const c_char, verbose: bool) -> *mut FsSearch {
    let pattern = CStr::from_ptr(pattern).to_bytes();
    if matches!(pattern.first(), Some(b'.' | b':' | b'/' | b'\\')) {
        Con_Printf(c"Don't use punctuation at the beginning of a search pattern!\n".as_ptr());
        return null_mut();
    }
    let packfile = if packfile.is_null() { None } else { Some(CStr::from_ptr(packfile).to_bytes()) };

    let mut results = UniqueStrings::default();
    let mut path = paths;
    while !path.is_null() {
        let search = &*path;
        if !search.pack.is_null() && !(*search.pack).vpack {
            let pack = &*search.pack;
            if packfile.map_or(true, |p| p == until_nul(&pack.shortname)) {
                search_pack(pack, pattern, verbose, &mut results);
            }
        } else if packfile.is_none() {
            search_directory(search.filename.as_ptr() as _, pattern, verbose, &mut results);
        }
        path = search.next;
    }

    let mut names = results.list.pointers();
    let count = sort_strings(&mut names, true);
    if count == 0 {
        return null_mut();
    }
    // one allocation: the struct, the pointers, the strings
    let names = &names[..count];
    let chars: usize = names.iter().map(|&s| CStr::from_ptr(s).count_bytes() + 1).sum();
    let search = xrs_fs_alloc(POOL_ZONE, size_of::<FsSearch>() + count * size_of::<*mut c_char>() + chars) as *mut FsSearch;
    let filenames = search.add(1) as *mut *mut c_char;
    let mut text = filenames.add(count) as *mut c_char;
    (*search).numfilenames = count as c_int;
    (*search).filenames = filenames;
    (*search).filenamesbuffer = text;
    for (i, &s) in names.iter().enumerate() {
        let size = CStr::from_ptr(s).count_bytes() + 1;
        core::ptr::copy_nonoverlapping(s, text, size);
        *filenames.add(i) = text;
        text = text.add(size);
    }
    search
}
