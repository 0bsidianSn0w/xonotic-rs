// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), Andreas Kirsch (Black), VorteX, bones_was_here,
// David Knapp (Cloudwalk) and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/prvm_cmds.c (VM_ftos, VM_strpad) and engine/utf8lib.c (u8_strpad, u8_strpad_colorcodes) of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Padding, and numbers as text. Floats are always formatted by the C library, through the engine's dpsnprintf, so
//! they come out as they always did. Whole numbers and padding are done here when the result fits; when it does not,
//! dpsnprintf does it all again, because it also prints the warning about it.

use super::{dpsnprintf, libc};
use crate::cltrace::c_int as float_to_int;
use crate::sys::cvar_t;
use crate::utf8::{u8_bytelen, u8_strnlen, xrs_u8_bytelen_colorcodes, xrs_u8_strnlen_colorcodes};
use core::ffi::{c_char, c_int};

extern "C" {
    static utf8_enable: cvar_t;
}

/// the decimal digits of `n`, at the end of `buf`
#[inline]
pub(crate) fn digits(mut n: u64, buf: &mut [u8; 20]) -> &[u8] {
    let mut i = 20;
    loop {
        i -= 1;
        buf[i] = b'0' + (n % 10) as u8;
        n /= 10;
        if n == 0 {
            break;
        }
    }
    &buf[i..]
}

/// writes `before` times `fill`, `s` and `after` spaces, if that fits
#[inline]
unsafe fn padded(out: *mut c_char, size: usize, before: usize, fill: u8, s: *const c_char, len: usize, after: usize) -> Option<c_int> {
    let total = before.checked_add(len)?.checked_add(after)?;
    if total >= size {
        return None;
    }
    if before > 0 {
        core::ptr::write_bytes(out as *mut u8, fill, before);
    }
    core::ptr::copy_nonoverlapping(s, out.add(before), len);
    if after > 0 {
        core::ptr::write_bytes(out.add(before + len) as *mut u8, b' ', after);
    }
    *out.add(total) = 0;
    Some(total as c_int)
}

/// `%*jd` or `%*ju` with only the flags `left` and `zero` (and for signed numbers `plus`, a character to put in front
/// of positive ones); None: it does not fit
#[inline]
pub(crate) unsafe fn integer(out: *mut c_char, size: usize, negative: bool, magnitude: u64, plus: Option<u8>, width: usize, left: bool, zero: bool) -> Option<c_int> {
    let mut buf = [0; 20];
    let d = digits(magnitude, &mut buf);
    let sign = if negative { Some(b'-') } else { plus };
    let signed = sign.is_some() as usize;
    let len = d.len() + signed;
    let pad = width.saturating_sub(len);
    if pad.checked_add(len)? >= size {
        return None;
    }
    let d = (d.as_ptr() as *const c_char, d.len());
    let put_sign = |at: usize| {
        if let Some(c) = sign {
            *out.add(at) = c as c_char;
        }
    };
    if left {
        put_sign(0);
        padded(out.add(signed), size - signed, 0, 0, d.0, d.1, pad)?;
    } else if zero {
        put_sign(0);
        padded(out.add(signed), size - signed, pad, b'0', d.0, d.1, 0)?;
    } else {
        padded(out, size, pad + signed, b' ', d.0, d.1, 0)?;
        put_sign(pad);
    }
    Some((pad + len) as c_int)
}

/// ftos: whole numbers without decimals, others with six. Returns the length.
///
/// # Safety
/// `out` holds `size` >= 48 bytes, enough for every float.
#[no_mangle]
pub unsafe extern "C" fn xrs_vm_ftos(out: *mut c_char, size: usize, v: f32) -> usize {
    let i = float_to_int(v);
    if i as f32 == v {
        // -0 prints its sign
        let negative = v.is_sign_negative();
        if let Some(n) = integer(out, size, negative, i.unsigned_abs() as u64, None, 0, false, false) {
            return n as usize;
        }
    }
    dpsnprintf(out, size, c"%f".as_ptr(), v as f64) as usize
}

/// strpad: `%*s` with the width `-pad` (`pad` > 0 pads on the right). Returns the length, or -1 as a size_t if it
/// does not fit.
///
/// # Safety
/// `s` is NUL-terminated, `out` holds `size` > 0 bytes and does not overlap it.
#[no_mangle]
pub unsafe extern "C" fn xrs_vm_strpad(out: *mut c_char, size: usize, s: *const c_char, pad: c_int) -> usize {
    let len = libc::strlen(s);
    let n = (pad.unsigned_abs() as usize).saturating_sub(len);
    let (before, after) = if pad > 0 { (0, n) } else { (n, 0) };
    match padded(out, size, before, b' ', s, len, after) {
        Some(n) => n as usize,
        None => dpsnprintf(out, size, c"%*s".as_ptr(), pad.wrapping_neg(), s) as isize as usize,
    }
}

/// u8_strpad: at least `min` and at most `max` characters of `s`. Returns the length or -1.
///
/// # Safety
/// `s` is NUL-terminated, `out` holds `size` > 0 bytes and does not overlap it.
pub(crate) unsafe fn strpad(out: *mut c_char, size: usize, s: *const c_char, left: bool, min: usize, max: usize) -> c_int {
    if utf8_enable.integer == 0 {
        let (width, prec) = (if left { (min as c_int).wrapping_neg() } else { min as c_int }, max as c_int);
        let n = libc::strlen(s);
        let n = if prec < 0 { n } else { n.min(prec as usize) };
        let pad = (width.unsigned_abs() as usize).saturating_sub(n);
        let (before, after) = if width < 0 { (0, pad) } else { (pad, 0) };
        return match padded(out, size, before, b' ', s, n, after) {
            Some(n) => n,
            None => dpsnprintf(out, size, c"%*.*s".as_ptr(), width, prec, s),
        };
    }
    let len = u8_bytelen(s, max);
    let width = if min == 0 { 0 } else { u8_strnlen(s, len) };
    pad_to(out, size, s, len, left, min.saturating_sub(width))
}

/// u8_strpad_colorcodes: as [`strpad`], color codes count nothing.
///
/// # Safety
/// As [`strpad`].
pub(crate) unsafe fn strpad_colorcodes(out: *mut c_char, size: usize, s: *const c_char, left: bool, min: usize, max: usize) -> c_int {
    // what is shorter than the maximum and has no broken characters is taken whole
    let all = libc::strlen(s);
    let whole = all <= max && (utf8_enable.integer == 0 || core::slice::from_raw_parts(s as *const u8, all).is_ascii());
    let len = if whole { all } else { xrs_u8_bytelen_colorcodes(s, max) };
    let width = if min == 0 { 0 } else { xrs_u8_strnlen_colorcodes(s, len) };
    pad_to(out, size, s, len, left, min.saturating_sub(width))
}

#[inline]
unsafe fn pad_to(out: *mut c_char, size: usize, s: *const c_char, len: usize, left: bool, pad: usize) -> c_int {
    let (before, after) = if left { (0, pad) } else { (pad, 0) };
    match padded(out, size, before, b' ', s, len, after) {
        Some(n) => n,
        None => dpsnprintf(out, size, c"%*s%.*s%*s".as_ptr(), before as c_int, c"".as_ptr(), len as c_int, s, after as c_int, c"".as_ptr()),
    }
}
