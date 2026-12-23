// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk) and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/model_shared.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! atof for script numbers, and printf's %f and %i for the model export. Both are the C library's results; only
//! the way there is shorter.

use core::ffi::{c_char, c_double};
use std::io::Write;

extern "C" {
    fn atof(s: *const c_char) -> c_double;
}

const POW10: [f64; 19] = [1e0, 1e1, 1e2, 1e3, 1e4, 1e5, 1e6, 1e7, 1e8, 1e9, 1e10, 1e11, 1e12, 1e13, 1e14, 1e15, 1e16, 1e17, 1e18];

/// atof. A plain decimal whose digits fit a double's mantissa is one correctly rounded division of two exact
/// numbers; anything else (exponents, hex, names, white space, many digits) goes to the C library.
///
/// # Safety
/// `s` is NUL-terminated.
#[inline]
pub unsafe fn parse_double(s: *const c_char) -> f64 {
    let mut p = s as *const u8;
    let negative = *p == b'-';
    if matches!(*p, b'-' | b'+') {
        p = p.add(1);
    }
    let (mut m, mut digits, mut fraction) = (0u64, 0, 0usize);
    while (*p).is_ascii_digit() {
        m = m.wrapping_mul(10).wrapping_add((*p - b'0') as u64);
        digits += 1;
        p = p.add(1);
    }
    if *p == b'.' {
        p = p.add(1);
        while (*p).is_ascii_digit() {
            m = m.wrapping_mul(10).wrapping_add((*p - b'0') as u64);
            digits += 1;
            fraction += 1;
            p = p.add(1);
        }
    }
    // 18 digits fit a u64
    if digits == 0 || digits > 18 || m > 1 << 53 || matches!(*p, b'e' | b'E' | b'x' | b'X') {
        return atof(s);
    }
    let v = m as f64 / POW10[fraction];
    if negative {
        -v
    } else {
        v
    }
}

fn push_u64(out: &mut Vec<u8>, mut v: u64) {
    let mut b = [0u8; 20];
    let mut i = b.len();
    loop {
        i -= 1;
        b[i] = b'0' + (v % 10) as u8;
        v /= 10;
        if v == 0 {
            break;
        }
    }
    out.extend_from_slice(&b[i..]);
}

/// %i
pub fn push_int(out: &mut Vec<u8>, v: i32) {
    if v < 0 {
        out.push(b'-');
    }
    push_u64(out, v.unsigned_abs() as u64);
}

/// %3i
pub fn push_int3(out: &mut Vec<u8>, v: i32) {
    let width = match v {
        0..=9 => 1,
        -9..=-1 | 10..=99 => 2,
        _ => 3,
    };
    for _ in width..3 {
        out.push(b' ');
    }
    push_int(out, v);
}

/// %f of a float: the exact value rounded to six decimals, ties to even as glibc does
pub fn push_float(out: &mut Vec<u8>, v: f32) {
    if v.is_sign_negative() {
        out.push(b'-');
    }
    if !v.is_finite() {
        out.extend_from_slice(if v.is_nan() { b"nan" } else { b"inf" });
        return;
    }
    let bits = v.to_bits();
    let e = ((bits >> 23) & 255) as i32;
    // the value is m * 2^-shift
    let m = (bits & 0x7fffff) | if e != 0 { 0x800000 } else { 0 };
    let shift = 150 - e.max(1);
    if shift <= 0 {
        // an integer, possibly a big one
        let _ = write!(out, "{:.6}", v.abs());
        return;
    }
    // m * 10^6 < 2^44, so from a shift of 46 on it is less than half a unit
    let n = m as u64 * 1_000_000;
    let millionths = if shift >= 46 {
        0
    } else {
        let (q, rest, half) = (n >> shift, n & ((1 << shift) - 1), 1u64 << (shift - 1));
        q + (rest > half || (rest == half && q & 1 == 1)) as u64
    };
    push_u64(out, millionths / 1_000_000);
    let mut f = (millionths % 1_000_000) as u32;
    let mut b = *b".000000";
    for d in b[1..].iter_mut().rev() {
        *d += (f % 10) as u8;
        f /= 10;
    }
    out.extend_from_slice(&b);
}
