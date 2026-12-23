// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), Andreas Kirsch (Black), VorteX, bones_was_here,
// David Knapp (Cloudwalk) and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/common.c (COM_ToLowerString, COM_ToUpperString) of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Upper and lower case. With utf8_enable the case tables of utf8lib.c are used; for ASCII they agree with the
//! plain conversion, so a string that is all ASCII is converted at once.

use super::bytes;
use crate::sys::cvar_t;
use crate::utf8::{u8_fromchar, u8_getchar_utf8_enabled};
use core::ffi::c_char;

extern "C" {
    static utf8_enable: cvar_t;
    fn u8_toupper(ch: i32) -> i32;
    fn u8_tolower(ch: i32) -> i32;
}

#[inline(always)]
unsafe fn convert(s: *const c_char, out: *mut c_char, size: usize, ascii: impl Fn(u8) -> u8, unicode: unsafe extern "C" fn(i32) -> i32) -> usize {
    if size == 0 {
        return 0;
    }
    let text = bytes(s);
    if utf8_enable.integer == 0 || text.is_ascii() {
        let n = text.len().min(size - 1);
        let o = core::slice::from_raw_parts_mut(out as *mut u8, n);
        for (o, c) in o.iter_mut().zip(text) {
            *o = ascii(*c);
        }
        *out.add(n) = 0;
        return n;
    }
    let (mut s, mut left, mut len) = (s, size, 0usize);
    while *s != 0 && left > 1 {
        let c = *s as u8;
        if c < 0x80 {
            *out.add(len) = ascii(c) as c_char;
            s = s.add(1);
            len += 1;
            left -= 1;
            continue;
        }
        *out.add(len) = 0;
        let ch = u8_getchar_utf8_enabled(s, &mut s);
        let n = u8_fromchar(unicode(ch as i32) as u32, out.add(len), left);
        if n <= 0 {
            // no valid character left, or (-1) no room for this one: the C adds that -1 to the length it returns
            return len.wrapping_add(n as isize as usize);
        }
        len += n as usize;
        left -= n as usize;
    }
    *out.add(len) = 0;
    len
}

/// `COM_ToLowerString`: returns the length written (one less when the last character did not fit, as the C).
///
/// # Safety
/// `s` is NUL-terminated, `out` holds `size` bytes and does not overlap it.
#[no_mangle]
pub unsafe extern "C" fn xrs_com_tolowerstring(s: *const c_char, out: *mut c_char, size: usize) -> usize {
    convert(s, out, size, |c| c.to_ascii_lowercase(), u8_tolower)
}

/// `COM_ToUpperString`, see [`xrs_com_tolowerstring`].
///
/// # Safety
/// `s` is NUL-terminated, `out` holds `size` bytes and does not overlap it.
#[no_mangle]
pub unsafe extern "C" fn xrs_com_toupperstring(s: *const c_char, out: *mut c_char, size: usize) -> usize {
    convert(s, out, size, |c| c.to_ascii_uppercase(), u8_toupper)
}
