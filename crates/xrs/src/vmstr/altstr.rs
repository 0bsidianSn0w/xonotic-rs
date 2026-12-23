// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), Andreas Kirsch (Black), VorteX, bones_was_here,
// David Knapp (Cloudwalk) and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/prvm_cmds.c (VM_altstr_*) of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Altstrings: lists of quoted strings inside one string ('one' 'two'), backslash escapes the next character. The
//! functions walk the string as the C does, which drops the backslashes from what altstr_set and altstr_ins copy.
//!
//! The C writes behind its buffer when the result of altstr_set or altstr_ins gets longer than a tempstring; here it
//! is cut.

use super::{bytes, Out};
use core::ffi::{c_char, c_int};

#[inline]
fn at(b: &[u8], i: usize) -> u8 {
    b.get(i).copied().unwrap_or(0)
}

/// altstr_count: the number of quoted strings.
///
/// # Safety
/// `s` is NUL-terminated.
#[no_mangle]
pub unsafe extern "C" fn xrs_altstr_count(s: *const c_char) -> c_int {
    let b = bytes(s);
    let (mut i, mut quotes) = (0, 0);
    while i < b.len() {
        match b[i] {
            b'\\' => i += 1,
            b'\'' => quotes += 1,
            _ => {}
        }
        i += 1;
    }
    quotes / 2
}

/// altstr_prepare: escapes the quotes of `s` (the last one that fits stays bare when there is room for one byte).
///
/// # Safety
/// `s` is NUL-terminated, `out` holds `size` > 1 bytes and does not overlap it.
#[no_mangle]
pub unsafe extern "C" fn xrs_altstr_prepare(s: *const c_char, out: *mut c_char, size: usize) -> usize {
    let mut o = Out::new(out, size);
    for &c in bytes(s) {
        if o.full() {
            break;
        }
        if c == b'\'' && o.len < size - 2 {
            o.push(b'\\');
        }
        o.push(c);
    }
    o.finish()
}

/// altstr_get: the string number `num` without its quotes; returns its length, or -1 if there is none.
///
/// # Safety
/// `s` is NUL-terminated, `out` holds `size` > 0 bytes and does not overlap it.
#[no_mangle]
pub unsafe extern "C" fn xrs_altstr_get(s: *const c_char, num: c_int, out: *mut c_char, size: usize) -> c_int {
    let mut p = s as *const u8;
    let mut quotes = num.wrapping_mul(2).wrapping_add(1);
    while *p != 0 && quotes != 0 {
        if *p == b'\\' {
            p = p.add(1);
            if *p == 0 {
                break;
            }
        } else if *p == b'\'' {
            quotes = quotes.wrapping_sub(1);
        }
        p = p.add(1);
    }
    if *p == 0 {
        return -1;
    }
    let out = out as *mut u8;
    let mut n = 0;
    // characters read: an escaped one counts as two against the size
    let mut left = size - 1;
    while left > 0 && *p != 0 && *p != b'\'' {
        if *p == b'\\' {
            p = p.add(1);
            if *p == 0 {
                break;
            }
            left -= 1;
        }
        *out.add(n) = *p;
        n += 1;
        p = p.add(1);
        left = left.saturating_sub(1);
    }
    *out.add(n) = 0;
    n as c_int
}

/// copies `b` until `quotes` quotes are done, and returns where it stopped
fn copy_quotes(b: &[u8], mut quotes: c_int, out: &mut Out) -> usize {
    let mut i = 0;
    while i < b.len() && quotes != 0 {
        if b[i] == b'\\' {
            i += 1;
            if i >= b.len() {
                break;
            }
        } else if b[i] == b'\'' {
            quotes = quotes.wrapping_sub(1);
        }
        out.push(b[i]);
        i += 1;
    }
    i
}

/// The start of altstr_set: everything in front of string number `num`, and `set`. Returns its length and the offset
/// in `s` of the text that follows it (from the closing quote on), which the caller appends.
///
/// # Safety
/// `s` and `set` are NUL-terminated, `out` holds `size` > 0 bytes and does not overlap them, `rest` is writable.
#[no_mangle]
pub unsafe extern "C" fn xrs_altstr_set(s: *const c_char, num: c_int, set: *const c_char, out: *mut c_char, size: usize, rest: *mut usize) -> usize {
    let b = bytes(s);
    let mut o = Out::new(out, size);
    let mut i = copy_quotes(b, num.wrapping_mul(2).wrapping_add(1), &mut o);
    o.extend(bytes(set));
    // over the old content
    while i < b.len() {
        if b[i] == b'\'' {
            break;
        }
        if b[i] == b'\\' {
            i += 1;
            if at(b, i) == 0 {
                break;
            }
        }
        i += 1;
    }
    *rest = i;
    o.finish()
}

/// The start of altstr_ins: everything up to string number `num`, and `set` in quotes; as [`xrs_altstr_set`].
///
/// # Safety
/// As [`xrs_altstr_set`].
#[no_mangle]
pub unsafe extern "C" fn xrs_altstr_ins(s: *const c_char, num: c_int, set: *const c_char, out: *mut c_char, size: usize, rest: *mut usize) -> usize {
    let mut o = Out::new(out, size);
    *rest = copy_quotes(bytes(s), num.wrapping_mul(2).wrapping_add(2).max(0), &mut o);
    o.push(b'\'');
    o.extend(bytes(set));
    o.push(b'\'');
    o.finish()
}
