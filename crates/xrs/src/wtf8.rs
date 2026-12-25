// Copyright (C) 2009-2026 DarkPlaces contributors,
// mainly Rudolf Polzer (divVerent), Blub\0, David Knapp (Cloudwalk), NaitLee and Ashley Rose Hale (LadyHavoc)
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/utf8lib.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Conversion between UTF-8 and the 16 bit characters of Windows' file functions (replaces towtf8, fromwtf8 and
//! wstrlen of engine/utf8lib.c). Halves of surrogate pairs are converted one by one (WTF-8), so any name of a file
//! comes back as it was. Characters of 4 bytes aren't known. Only Windows uses this, but it is built and tested
//! everywhere.

use core::ffi::{c_char, c_int};

/// towtf8: returns the length without the terminator; stops at the first character that doesn't fit into `maxlen`
///
/// # Safety
/// `wstr` has `wlen` characters, `str` room for `maxlen` bytes and a terminator.
#[no_mangle]
pub unsafe extern "C" fn xrs_towtf8(wstr: *const u16, wlen: c_int, str: *mut c_char, maxlen: c_int) -> c_int {
    let out = str as *mut u8;
    let mut p = 0;
    for i in 0..wlen.max(0) as usize {
        let c = *wstr.add(i);
        let tail = |shift: u32| 0x80 | (c >> shift & 0x3f) as u8;
        let (bytes, n) = match c {
            0..=0x7f => ([c as u8, 0, 0], 1),
            0x80..=0x7ff => ([0xc0 | (c >> 6) as u8, tail(0), 0], 2),
            _ => ([0xe0 | (c >> 12) as u8, tail(6), tail(0)], 3),
        };
        if p + n > maxlen {
            break;
        }
        core::ptr::copy_nonoverlapping(bytes.as_ptr(), out.add(p as usize), n as usize);
        p += n;
    }
    *out.add(p as usize) = 0;
    p
}

/// fromwtf8: returns the length without the terminator, or -1 for invalid text. (Then the C left the end of `wstr`
/// open, which not all of its callers expect; here it is terminated behind the valid part.)
///
/// # Safety
/// `str` has `len` bytes and a terminator, `wstr` room for `maxwlen` characters and a terminator.
#[no_mangle]
pub unsafe extern "C" fn xrs_fromwtf8(str: *const c_char, len: c_int, wstr: *mut u16, maxwlen: c_int) -> c_int {
    let input = str as *const u8;
    let len = len.max(0) as usize;
    let mut p = 0;
    let mut i = 0;
    let valid = 'text: loop {
        if i >= len || p >= maxwlen {
            break true;
        }
        let byte = *input.add(i);
        i += 1;
        let (mut c, more) = match byte {
            0..=0x7f => (byte as u16, 0),
            0xc0..=0xdf => (byte as u16 & 0x1f, 1),
            0xe0..=0xef => (byte as u16 & 0x0f, 2),
            // the C knows no characters of 4 bytes, and takes this for one with a sign
            0xf0..=0xf7 => (byte as i8 as u16, 0),
            _ => break false,
        };
        for _ in 0..more {
            let byte = *input.add(i);
            i += 1;
            if byte & 0xc0 != 0x80 {
                break 'text false;
            }
            c = c << 6 | (byte & 0x3f) as u16;
        }
        *wstr.add(p as usize) = c;
        p += 1;
    };
    *wstr.add(p as usize) = 0;
    if valid { p } else { -1 }
}

/// wstrlen
///
/// # Safety
/// `wstr` is terminated.
#[no_mangle]
pub unsafe extern "C" fn xrs_wstrlen(wstr: *const u16) -> c_int {
    let mut n = 0;
    while *wstr.add(n) != 0 {
        n += 1;
    }
    n as c_int
}
