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

//! Path strings: FS_CheckNastyPath, FS_FileExtension, FS_FileWithoutPath, FS_StripExtension, FS_DefaultExtension.

use core::ffi::{c_char, c_int, CStr};

#[inline]
fn is_separator(c: u8) -> bool {
    matches!(c, b'/' | b'\\' | b':')
}

/// FS_CheckNastyPath: 0 if the path is fine, 1 if it isn't portable, 2 if it could leave the game directory (or is
/// useless). The C looks for one thing after the other; not portable (1) comes before everything but the empty
/// path, so one pass that remembers whether it saw a reason for 2 gives the same number.
fn check_nasty(mut path: impl Iterator<Item = u8>, isgamedir: bool) -> c_int {
    let Some(first) = path.next() else {
        return 2; // would be the parent directory
    };
    if matches!(first, b'\\' | b':') {
        return 1;
    }
    let mut outside = first == b'/';
    let mut prev = first;
    for c in path {
        match c {
            // Windows' and Mac's separators, the root of a drive
            b'\\' | b':' => return 1,
            // Amiga: // is the parent directory
            b'/' if prev == b'/' => return 1,
            // "..", and a dot before or after a slash
            b'/' if prev == b'.' => outside = true,
            b'.' if prev == b'.' || prev == b'/' => outside = true,
            _ => {}
        }
        prev = c;
    }
    if outside || (isgamedir && prev == b'/') {
        2
    } else {
        0
    }
}

/// FS_CheckNastyPath
///
/// # Safety
/// `path` NUL-terminated.
#[no_mangle]
pub unsafe extern "C" fn xrs_fs_checknastypath(path: *const c_char, isgamedir: bool) -> c_int {
    let bytes = (0..).map(|i| *path.add(i) as u8);
    check_nasty(bytes.take_while(|&c| c != 0), isgamedir)
}

/// where the last path element starts
#[inline]
fn basename_start(path: &[u8]) -> usize {
    path.iter().rposition(|&c| is_separator(c)).map_or(0, |i| i + 1)
}

/// what follows the last dot of the last path element, or nothing
pub(super) fn extension(path: &[u8]) -> &[u8] {
    match path.iter().rposition(|&c| c == b'.' || is_separator(c)) {
        Some(i) if path[i] == b'.' => &path[i + 1..],
        _ => &[],
    }
}

/// FS_FileExtension: what follows the last dot of the last path element, or ""
///
/// # Safety
/// `path` NUL-terminated.
#[no_mangle]
pub unsafe extern "C" fn xrs_fs_fileextension(path: *const c_char) -> *const c_char {
    let s = CStr::from_ptr(path).to_bytes();
    match extension(s) {
        [] => c"".as_ptr(),
        e => path.add(s.len() - e.len()),
    }
}

/// FS_FileWithoutPath: the last path element
///
/// # Safety
/// `path` NUL-terminated.
#[no_mangle]
pub unsafe extern "C" fn xrs_fs_filewithoutpath(path: *const c_char) -> *const c_char {
    path.add(basename_start(CStr::from_ptr(path).to_bytes()))
}

/// FS_StripExtension: copies `input` (as much as fits) without the last dot of the last path element and what
/// follows it. As in the C the copied extension stays behind the new terminator.
///
/// # Safety
/// `input` NUL-terminated, `out` valid for `size_out` bytes; they may be the same buffer.
#[no_mangle]
pub unsafe extern "C" fn xrs_fs_stripextension(input: *const c_char, out: *mut c_char, size_out: usize) {
    if size_out == 0 {
        return;
    }
    let (input, out) = (input as *const u8, out as *mut u8);
    let mut n = 0;
    while n < size_out - 1 && *input.add(n) != 0 {
        *out.add(n) = *input.add(n);
        n += 1;
    }
    // then look for the dot from the end, where it is
    let copied = core::slice::from_raw_parts(out, n);
    let end = match copied.iter().rposition(|&c| c == b'.' || is_separator(c)) {
        Some(i) if copied[i] == b'.' => i,
        _ => n,
    };
    *out.add(end) = 0;
}

/// The test in FS_DefaultExtension: does the path have an extension already? Only / ends the last element here,
/// and a dot at the very start doesn't count.
///
/// # Safety
/// `path` NUL-terminated.
#[no_mangle]
pub unsafe extern "C" fn xrs_fs_hasextension(path: *const c_char) -> bool {
    let s = CStr::from_ptr(path).to_bytes();
    let last = s.iter().rposition(|&c| c == b'.' || c == b'/').unwrap_or(0);
    last > 0 && s[last] == b'.'
}

/// FS_SanitizePath: backslashes become slashes
///
/// # Safety
/// `path` NUL-terminated and writable.
#[no_mangle]
pub unsafe extern "C" fn xrs_fs_sanitizepath(path: *mut c_char) {
    let len = CStr::from_ptr(path).count_bytes();
    for c in core::slice::from_raw_parts_mut(path as *mut u8, len) {
        if *c == b'\\' {
            *c = b'/';
        }
    }
}
