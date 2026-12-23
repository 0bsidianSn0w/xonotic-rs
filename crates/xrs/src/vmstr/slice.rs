// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), Andreas Kirsch (Black), VorteX, bones_was_here,
// David Knapp (Cloudwalk) and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/prvm_cmds.c (VM_substring, VM_strstrofs, VM_str2chr, VM_chr2str, VM_chr) of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Parts of strings, by character index. With utf8_enable 0 a character is a byte.

use super::libc;
use crate::cltrace::c_int as float_to_int;
use crate::sys::cvar_t;
use crate::utf8::{u8_bytelen, u8_fromchar, u8_getchar_utf8_enabled, u8_strlen, u8_strnlen};
use core::ffi::{c_char, c_int};

extern "C" {
    static utf8_enable: cvar_t;
}

#[inline]
fn enabled() -> bool {
    unsafe { utf8_enable.integer != 0 }
}

/// u8_bytelen, without the slow way to the end of the string when a character is a byte
#[inline]
unsafe fn bytelen(s: *const c_char, chars: usize) -> usize {
    if chars == 0 {
        0
    } else if enabled() {
        u8_bytelen(s, chars)
    } else {
        libc::strlen(s).min(chars)
    }
}

/// u8_byteofs with utf8_enable: where character `i` starts. The decoder only runs for characters that need it.
unsafe fn byteofs(s: *const c_char, mut i: usize) -> Option<usize> {
    let mut p = s;
    loop {
        let c = *p as u8;
        if c == 0 {
            return None;
        }
        if c < 0x80 {
            if i == 0 {
                return Some(p.offset_from(s) as usize);
            }
            p = p.add(1);
        } else {
            let mut end = p;
            let ch = u8_getchar_utf8_enabled(p, &mut end);
            if ch == 0 {
                return None; // only invalid bytes are left
            }
            if i == 0 {
                // the character may start behind invalid bytes: it ends at `end`
                let len = if ch < 0x80 { 1 } else if ch < 0x800 { 2 } else if ch < 0x10000 { 3 } else { 4 };
                return Some(end.offset_from(s) as usize - len);
            }
            p = end;
        }
        i -= 1;
    }
}

/// The bytes of substring(s, start, length): returns their number and stores their offset. Negative `start` and
/// `length` count from the end of the string (FTE_STRINGS); a `length` that stays negative takes the whole rest.
///
/// # Safety
/// `s` is NUL-terminated, `offset` writable.
#[no_mangle]
pub unsafe extern "C" fn xrs_vm_substring(s: *const c_char, mut start: c_int, mut length: c_int, offset: *mut usize) -> usize {
    let on = enabled();
    let size = if on { 0 } else { libc::strlen(s) };
    let mut chars = 0;
    let count = || (if on { u8_strlen(s) } else { size }) as c_int;
    if start < 0 {
        chars = count();
        start = start.wrapping_add(chars).max(0).min(chars);
    }
    if length < 0 {
        if chars == 0 {
            chars = count();
        }
        length = length.wrapping_add(chars.wrapping_sub(start).wrapping_add(1));
    }
    let (start, length) = (start as usize, length as isize as usize);
    *offset = 0;
    if on {
        let Some(ofs) = byteofs(s, start) else { return 0 };
        *offset = ofs;
        u8_bytelen(s.add(ofs), length)
    } else {
        if start > size {
            return 0;
        }
        *offset = start;
        length.min(size - start)
    }
}

/// strstrofs: the character index of the first `find` in `s` from byte length of `first` characters on, or -1.
///
/// # Safety
/// Both strings are NUL-terminated.
#[no_mangle]
pub unsafe extern "C" fn xrs_vm_strstrofs(s: *const c_char, find: *const c_char, first: c_int) -> f32 {
    // never past the end, so the C's test for that is not needed
    let from = bytelen(s, first as isize as usize);
    let hit = libc::strstr(s.add(from), find);
    if hit.is_null() {
        return -1.0;
    }
    let n = hit.offset_from(s) as usize;
    if !enabled() || core::slice::from_raw_parts(s as *const u8, n).is_ascii() {
        n as f32
    } else {
        u8_strnlen(s, n) as f32
    }
}

/// str2chr: the character at `index`, 0 if there is none.
///
/// # Safety
/// `s` is NUL-terminated.
#[no_mangle]
pub unsafe extern "C" fn xrs_vm_str2chr(s: *const c_char, index: c_int) -> f32 {
    let p = s.add(bytelen(s, index as isize as usize));
    if enabled() {
        u8_getchar_utf8_enabled(p, core::ptr::null_mut()) as f32
    } else {
        *p as u8 as f32
    }
}

/// u8_fromchar for a character number that comes from QuakeC, with the C's signed compare: a negative one is "less
/// than 0x80" and gives its low byte. (utf8.rs takes the number as unsigned and gives nothing.)
///
/// # Safety
/// `to` holds `size` bytes.
pub(crate) unsafe fn fromchar(w: i32, to: *mut c_char, size: usize) -> c_int {
    if w < 0 && size >= 2 {
        *to = w as c_char;
        *to.add(1) = 0;
        return 1;
    }
    u8_fromchar(w as u32, to, size)
}

/// chr2str and chr: the string of the characters `chars`, which are `stride` floats apart. Returns its length.
///
/// # Safety
/// `chars` holds `n` numbers, `out` 4 * `n` + 1 bytes.
#[no_mangle]
pub unsafe extern "C" fn xrs_vm_chr2str(chars: *const f32, n: c_int, stride: usize, out: *mut c_char) -> usize {
    let mut len = 0;
    for i in 0..n as usize {
        len += fromchar(float_to_int(*chars.add(i * stride)), out.add(len), 5) as usize;
    }
    *out.add(len) = 0;
    len
}
