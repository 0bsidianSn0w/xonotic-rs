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

//! UTF-8 strings (replaces the decoding, length, offset and conversion functions of engine/utf8lib.c; the padding
//! functions, which format through dpsnprintf, and the case tables stay in C for now).
//! Exact, quirks included: u8_analyze reads past `maxlen` inside a multibyte sequence (only a NUL or a
//! non-continuation byte stops it), u8_wcstombs adds u8_fromchar's -1 to its output pointer, u8_encodech turns -1
//! into a huge length. Everything with `utf8_enable 0` behaves as the C's byte-per-character fallbacks.

use crate::sys::{cvar_t, qbool};
use std::ffi::c_char;

extern "C" {
    static utf8_enable: cvar_t;
    static u8_quake2utf8map: [u32; 256];
    fn COM_StringLengthNoColors(s: *const c_char, size_s: usize, valid: *mut qbool) -> usize;
}

const STRING_COLOR_TAG: u8 = b'^';
const STRING_COLOR_RGB_TAG_CHAR: u8 = b'x';
const ANALYZE_INFINITY: usize = 7;

/// bytes of the sequence a byte starts (0: invalid start, a continuation byte, C0/C1, F5 and up)
static LENGTHS: [u8; 256] = {
    let mut t = [0u8; 256];
    let mut i = 0;
    while i < 256 {
        t[i] = match i {
            0x00..=0x7f => 1,
            0xc2..=0xdf => 2,
            0xe0..=0xef => 3,
            0xf0..=0xf4 => 4,
            _ => 0,
        };
        i += 1;
    }
    t
};
/// the smallest codepoint each length may encode
static RANGE: [u32; 5] = [1, 1, 0x80, 0x800, 0x10000];

#[inline]
pub(crate) fn enabled() -> bool {
    unsafe { utf8_enable.integer != 0 }
}

#[inline]
unsafe fn at(s: *const u8, i: usize) -> u8 {
    *s.add(i)
}

/// `u8_analyze`: the next valid character at or after `s`: Some((start, len, codepoint)), or None with the
/// offset where the search stopped
#[inline]
unsafe fn analyze(s: *const u8, maxlen: usize) -> Result<(usize, usize, u32), usize> {
    let mut i = 0usize;
    'find: loop {
        let mut bits = 0usize;
        while i < maxlen && at(s, i) != 0 {
            bits = LENGTHS[at(s, i) as usize] as usize;
            if bits != 0 {
                break;
            }
            i += 1;
        }
        if i >= maxlen || at(s, i) == 0 {
            return Err(i);
        }
        if bits == 1 {
            return Ok((i, 1, at(s, i) as u32));
        }
        let mut ch = (at(s, i) & (0xffu32 >> bits) as u8) as u32;
        for j in 1..bits {
            let c = at(s, i + j);
            if c & 0xc0 != 0x80 {
                i += j;
                continue 'find;
            }
            ch = (ch << 6) | (c & 0x3f) as u32;
        }
        if ch < RANGE[bits] || ch >= 0x10ffff {
            i += bits;
            continue 'find;
        }
        return Ok((i, bits, ch));
    }
}

/// `u8_analyze` for the C (utf8lib.c keeps its static name for its remaining functions)
///
/// # Safety
/// `s` is readable up to its terminating NUL.
#[no_mangle]
pub unsafe extern "C" fn xrs_u8_analyze(s: *const c_char, start: *mut usize, len: *mut usize, ch: *mut u32, maxlen: usize) -> qbool {
    match analyze(s as *const u8, maxlen) {
        Ok((st, ln, c)) => {
            if !start.is_null() {
                *start = st;
            }
            if !len.is_null() {
                *len = ln;
            }
            if !ch.is_null() {
                *ch = c;
            }
            true
        }
        Err(st) => {
            if !start.is_null() {
                *start = st;
            }
            if !len.is_null() {
                *len = 0;
            }
            false
        }
    }
}

unsafe fn strlen(s: *const u8) -> usize {
    let mut n = 0;
    while *s.add(n) != 0 {
        n += 1;
    }
    n
}

/// # Safety
/// A NUL-terminated string.
#[no_mangle]
pub unsafe extern "C" fn u8_strlen(s: *const c_char) -> usize {
    let mut s = s as *const u8;
    if !enabled() {
        return strlen(s);
    }
    let mut len = 0;
    while *s != 0 {
        if *s < 0x80 {
            len += 1;
            s = s.add(1);
            continue;
        }
        if *s < 0xc2 {
            s = s.add(1);
            continue;
        }
        match analyze(s, ANALYZE_INFINITY) {
            Ok((st, ln, _)) => {
                s = s.add(st + ln);
                len += 1;
            }
            Err(_) => break,
        }
    }
    len
}

#[inline]
unsafe fn colorcode_skipwidth(s: *const u8) -> usize {
    if *s == STRING_COLOR_TAG {
        let c1 = *s.add(1);
        if c1.is_ascii_digit() {
            return 2;
        } else if c1 == STRING_COLOR_RGB_TAG_CHAR && (*s.add(2)).is_ascii_hexdigit() && (*s.add(3)).is_ascii_hexdigit() && (*s.add(4)).is_ascii_hexdigit() {
            return 5;
        } else if c1 == STRING_COLOR_TAG {
            return 1; // special case, do NOT call colorcode_skipwidth for next char
        }
    }
    0
}

/// # Safety
/// A NUL-terminated string.
#[no_mangle]
pub unsafe extern "C" fn u8_strnlen(s: *const c_char, mut n: usize) -> usize {
    let mut s = s as *const u8;
    if !enabled() {
        let len = strlen(s);
        return len.min(n);
    }
    let mut len = 0;
    while *s != 0 && n != 0 {
        if *s < 0x80 {
            len += 1;
            s = s.add(1);
            n -= 1;
            continue;
        }
        if *s < 0xc2 {
            s = s.add(1);
            n -= 1;
            continue;
        }
        match analyze(s, n) {
            Ok((st, ln, _)) => {
                if n < st + ln {
                    return len;
                }
                len += 1;
                n -= st + ln;
                s = s.add(st + ln);
            }
            Err(_) => break,
        }
    }
    len
}

/// u8_strnlen_colorcodes (static in the C; utf8lib.c's u8_strpad_colorcodes calls it)
///
/// # Safety
/// A NUL-terminated string.
#[no_mangle]
pub unsafe extern "C" fn xrs_u8_strnlen_colorcodes(s: *const c_char, mut n: usize) -> usize {
    let mut s = s as *const u8;
    let mut len = 0;
    while *s != 0 && n != 0 {
        let w = colorcode_skipwidth(s);
        n = n.wrapping_sub(w);
        s = s.add(w);
        if w > 1 {
            continue;
        }
        if *s < 0x80 || !enabled() {
            len += 1;
            s = s.add(1);
            n = n.wrapping_sub(1);
            continue;
        }
        if *s < 0xc2 {
            s = s.add(1);
            n = n.wrapping_sub(1);
            continue;
        }
        match analyze(s, n) {
            Ok((st, ln, _)) => {
                if n < st + ln {
                    return len;
                }
                len += 1;
                n -= st + ln;
                s = s.add(st + ln);
            }
            Err(_) => break,
        }
    }
    len
}

/// # Safety
/// A NUL-terminated string.
#[no_mangle]
pub unsafe extern "C" fn u8_bytelen(s: *const c_char, mut n: usize) -> usize {
    let mut s = s as *const u8;
    if !enabled() {
        let len = strlen(s);
        return len.min(n);
    }
    let mut len = 0;
    while *s != 0 && n != 0 {
        if *s < 0x80 {
            len += 1;
            s = s.add(1);
            n -= 1;
            continue;
        }
        if *s < 0xc2 {
            s = s.add(1);
            len += 1;
            continue;
        }
        match analyze(s, ANALYZE_INFINITY) {
            Ok((st, ln, _)) => {
                n -= 1;
                s = s.add(st + ln);
                len += st + ln;
            }
            Err(_) => break,
        }
    }
    len
}

/// u8_bytelen_colorcodes (static in the C; utf8lib.c's u8_strpad_colorcodes calls it)
///
/// # Safety
/// A NUL-terminated string.
#[no_mangle]
pub unsafe extern "C" fn xrs_u8_bytelen_colorcodes(s: *const c_char, mut n: usize) -> usize {
    let mut s = s as *const u8;
    let mut len = 0usize;
    while *s != 0 && n != 0 {
        let w = colorcode_skipwidth(s);
        len += w;
        s = s.add(w);
        if w > 1 {
            continue;
        }
        if *s < 0x80 || !enabled() {
            len += 1;
            s = s.add(1);
            n -= 1;
            continue;
        }
        if *s < 0xc2 {
            s = s.add(1);
            len += 1;
            continue;
        }
        match analyze(s, ANALYZE_INFINITY) {
            Ok((st, ln, _)) => {
                n -= 1;
                s = s.add(st + ln);
                len += st + ln;
            }
            Err(_) => break,
        }
    }
    len
}

/// # Safety
/// A NUL-terminated string; `len` null or writable.
#[no_mangle]
pub unsafe extern "C" fn u8_byteofs(s: *const c_char, mut i: usize, len: *mut usize) -> i32 {
    let s = s as *const u8;
    if !enabled() {
        if strlen(s) < i {
            if !len.is_null() {
                *len = 0;
            }
            return -1;
        }
        if !len.is_null() {
            *len = 1;
        }
        return i as i32;
    }
    let (mut ofs, mut ln) = (0usize, 0usize);
    loop {
        ofs += ln;
        match analyze(s.add(ofs), ANALYZE_INFINITY) {
            Ok((st, l, _)) => {
                ofs += st;
                ln = l;
            }
            Err(_) => return -1,
        }
        let more = i > 0;
        i = i.wrapping_sub(1);
        if !more {
            break;
        }
    }
    if !len.is_null() {
        *len = ln;
    }
    ofs as i32
}

/// # Safety
/// A NUL-terminated string; `len` null or writable.
#[no_mangle]
pub unsafe extern "C" fn u8_charidx(s: *const c_char, i: usize, len: *mut usize) -> i32 {
    let s = s as *const u8;
    if !enabled() {
        if !len.is_null() {
            *len = 0;
        }
        return i as i32;
    }
    let (mut ofs, mut pofs, mut idx) = (0usize, 0usize, 0i32);
    while ofs < i && at(s, ofs) != 0 {
        let c = at(s, ofs);
        if c < 0x80 {
            pofs = ofs;
            idx += 1;
            ofs += 1;
            continue;
        }
        if c < 0xc2 {
            ofs += 1;
            continue;
        }
        let (st, ln) = match analyze(s.add(ofs), ANALYZE_INFINITY) {
            Ok((st, ln, _)) => (st, ln),
            Err(_) => return -1,
        };
        if ofs + st > i {
            if !len.is_null() {
                *len = i - pofs;
            }
            return idx;
        }
        idx += 1;
        pofs = ofs + st;
        ofs += st + ln;
        if ofs > i {
            if !len.is_null() {
                *len = i - pofs;
            }
            return idx;
        }
    }
    if !len.is_null() {
        *len = 0;
    }
    idx
}

/// # Safety
/// A NUL-terminated string.
#[no_mangle]
pub unsafe extern "C" fn u8_prevbyte(s: *const c_char, i: usize) -> usize {
    let s = s as *const u8;
    if !enabled() {
        return i.saturating_sub(1);
    }
    let (mut lastofs, mut ofs) = (0usize, 0usize);
    while ofs < i && at(s, ofs) != 0 {
        let c = at(s, ofs);
        if c < 0x80 {
            lastofs = ofs;
            ofs += 1;
            continue;
        }
        if c < 0xc2 {
            ofs += 1;
            continue;
        }
        let (st, ln) = match analyze(s.add(ofs), ANALYZE_INFINITY) {
            Ok((st, ln, _)) => (st, ln),
            Err(_) => return lastofs,
        };
        if ofs + st > i {
            return lastofs;
        }
        if ofs + st + ln >= i {
            return ofs + st;
        }
        lastofs = ofs;
        ofs += st + ln;
    }
    lastofs
}

#[inline]
unsafe fn getnchar(s: *const c_char, end: *mut *const c_char, maxlen: usize) -> u32 {
    let (st, ln, ch) = match analyze(s as *const u8, maxlen) {
        Ok(v) => v,
        Err(st) => (st, 0, 0),
    };
    if !end.is_null() {
        *end = s.add(st + ln);
    }
    ch
}

/// # Safety
/// A NUL-terminated string; `end` null or writable.
#[no_mangle]
pub unsafe extern "C" fn u8_getchar_utf8_enabled(s: *const c_char, end: *mut *const c_char) -> u32 {
    getnchar(s, end, ANALYZE_INFINITY)
}

/// # Safety
/// A NUL-terminated string; `end` null or writable.
#[no_mangle]
pub unsafe extern "C" fn u8_getnchar_utf8_enabled(s: *const c_char, end: *mut *const c_char, maxlen: usize) -> u32 {
    getnchar(s, end, maxlen)
}

/// # Safety
/// `to` holds `maxlen` bytes.
#[no_mangle]
pub unsafe extern "C" fn u8_fromchar(mut w: u32, to: *mut c_char, maxlen: usize) -> i32 {
    let to = to as *mut u8;
    if maxlen < 1 || w == 0 {
        return 0;
    }
    let en = enabled();
    // Uchar is signed in the C, so a negative number counts as less than 0x80 and gives its low byte
    if w as i32 >= 0xe000 && !en {
        w -= 0xe000;
    }
    if (w as i32) < 0x80 || !en {
        *to = w as u8;
        if maxlen < 2 {
            return -1;
        }
        *to.add(1) = 0;
        return 1;
    }
    let n = if w < 0x800 {
        2
    } else if w < 0x10000 {
        3
    } else if w <= 0x10ffff {
        4
    } else {
        return 0;
    };
    if maxlen < n + 1 {
        *to = 0;
        return -1;
    }
    *to.add(n) = 0;
    for k in (1..n).rev() {
        *to.add(k) = 0x80 | (w & 0x3f) as u8;
        w >>= 6;
    }
    *to = [0, 0, 0xc0, 0xe0, 0xf0][n] | w as u8;
    n as i32
}

/// # Safety
/// `buf16` holds 16 bytes; `l` null or writable.
#[no_mangle]
pub unsafe extern "C" fn u8_encodech(ch: u32, l: *mut usize, buf16: *mut c_char) -> *mut c_char {
    // size_t len = u8_fromchar(...): -1 becomes a huge length, which is > 0
    let len = u8_fromchar(ch, buf16, 16) as isize as usize;
    if len > 0 {
        if !l.is_null() {
            *l = len;
        }
        return buf16;
    }
    std::ptr::null_mut()
}

/// the u8_getchar macro of utf8lib.h
#[inline]
pub(crate) unsafe fn getchar_macro(s: *const c_char, end: &mut *const c_char) -> u32 {
    if enabled() {
        u8_getchar_utf8_enabled(s, end)
    } else {
        *end = s.add(1);
        u8_quake2utf8map[*(s as *const u8) as usize]
    }
}

/// the u8_getnchar macro of utf8lib.h, for the other ports (`maxlen` > 0)
#[inline]
pub(crate) unsafe fn getnchar_macro(s: *const c_char, end: &mut *const c_char, maxlen: usize) -> u32 {
    if enabled() {
        getnchar(s, end, maxlen)
    } else if maxlen == 0 {
        *end = s;
        0
    } else {
        *end = s.add(1);
        u8_quake2utf8map[*(s as *const u8) as usize]
    }
}

/// # Safety
/// `wcs` holds `maxlen` characters, `mb` NUL-terminated.
#[no_mangle]
pub unsafe extern "C" fn u8_mbstowcs(wcs: *mut u32, mut mb: *const c_char, maxlen: usize) -> usize {
    if maxlen < 1 {
        return 0;
    }
    let mut i = 0;
    while *mb != 0 && i < maxlen - 1 {
        let ch = getchar_macro(mb, &mut mb);
        if ch == 0 {
            break;
        }
        *wcs.add(i) = ch;
        i += 1;
    }
    *wcs.add(i) = 0;
    i
}

/// # Safety
/// `mb` holds `maxlen` bytes, `wcs` 0-terminated.
#[no_mangle]
pub unsafe extern "C" fn u8_wcstombs(mb: *mut c_char, wcs: *const u32, maxlen: usize) -> usize {
    if maxlen < 2 {
        return 0;
    }
    let start = mb;
    let mut mb = mb;
    let mut i = 0;
    while *wcs.add(i) != 0 && i < maxlen - 1 {
        let n = u8_fromchar(*wcs.add(i), mb, maxlen - i);
        mb = mb.wrapping_offset(n as isize);
        i += 1;
    }
    *mb = 0;
    mb.offset_from(start) as usize
}

/// # Safety
/// `s` NUL-terminated (or `size_s` bytes long), `valid` null or writable.
#[allow(non_snake_case)]
#[no_mangle]
pub unsafe extern "C" fn u8_COM_StringLengthNoColors(s0: *const c_char, size_s: usize, valid: *mut qbool) -> usize {
    if !enabled() {
        return COM_StringLengthNoColors(s0, size_s, valid);
    }
    let mut s = s0 as *const u8;
    let end = if size_s != 0 { s.add(size_s) } else { std::ptr::null() };
    let rd = |p: *const u8| if p == end { 0 } else { *p };
    let set = |v: bool| {
        if !valid.is_null() {
            *valid = v;
        }
    };
    let mut len = 0usize;
    loop {
        match rd(s) {
            0 => {
                set(true);
                return len;
            }
            STRING_COLOR_TAG => {
                s = s.add(1);
                match rd(s) {
                    STRING_COLOR_RGB_TAG_CHAR => {
                        if s.add(1) != end && (*s.add(1)).is_ascii_hexdigit() && s.add(2) != end && (*s.add(2)).is_ascii_hexdigit() && s.add(3) != end && (*s.add(3)).is_ascii_hexdigit() {
                            s = s.add(3);
                        } else {
                            len += 2;
                        }
                    }
                    0 => {
                        len += 1;
                        set(false);
                        return len;
                    }
                    STRING_COLOR_TAG => len += 1,
                    b'0'..=b'9' => {}
                    _ => len += 2,
                }
                s = s.add(1);
                continue;
            }
            _ => {}
        }
        if *s < 0x80 {
            len += 1;
            s = s.add(1);
            continue;
        }
        if *s < 0xc2 {
            s = s.add(1);
            continue;
        }
        match analyze(s, ANALYZE_INFINITY) {
            Ok((st, ln, _)) => {
                if !end.is_null() && s.add(st + ln) > end {
                    set(true);
                    return len;
                }
                s = s.add(st + ln);
                len += 1;
            }
            Err(_) => {
                set(true);
                return len;
            }
        }
    }
}
