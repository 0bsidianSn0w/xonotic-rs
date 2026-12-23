// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk) and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/com_msg.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Writing strings, coordinates and angles.

use super::buffer::{get_space, put};
use super::{angle_is_byte, coord_of, Coord, Protocol};
use crate::sys::sizebuf_t;
use core::ffi::{c_char, c_int, CStr};
use core::ptr::copy_nonoverlapping;

/// C's (int) of a double as the engine's C compiles it on this CPU. x86 (cvttsd2si): out of range and NaN give
/// INT_MIN. Elsewhere (arm64 fcvtzs) it saturates and NaN gives 0, which is Rust's `as`.
#[inline(always)]
pub(crate) fn c_int_f64(x: f64) -> i32 {
    #[cfg(target_arch = "x86_64")]
    // SAFETY: SSE2 is part of x86-64
    unsafe {
        use core::arch::x86_64::{_mm_cvttsd_si32, _mm_set_sd};
        _mm_cvttsd_si32(_mm_set_sd(x))
    }
    #[cfg(not(target_arch = "x86_64"))]
    if cfg!(target_arch = "x86") && !(x > -2147483649.0 && x < 2147483648.0) {
        i32::MIN
    } else {
        x as i32
    }
}

/// Q_rint of mathlib.h: to nearest, halves away from zero (computed in double)
#[inline(always)]
pub(crate) fn q_rint(x: f64) -> i32 {
    c_int_f64(if x > 0.0 { x + 0.5 } else { x - 0.5 })
}

/// MSG_WriteShort: the low 16 bits
#[inline(always)]
pub(crate) unsafe fn short(sb: &mut sizebuf_t, v: i32) {
    put(sb, (v as u16).to_le_bytes());
}

#[inline(always)]
unsafe fn coord(sb: &mut sizebuf_t, f: f32, kind: Coord) {
    match kind {
        Coord::I13 => short(sb, q_rint((f * 8.0) as f64)),
        Coord::I16 => short(sb, q_rint(f as f64)),
        Coord::F32 => put(sb, f.to_le_bytes()),
    }
}

/// MSG_WriteString: with the terminator; null is written as an empty string
///
/// # Safety
/// `sb` is a valid buffer (see `get_space`); `s` is null or NUL-terminated and not part of the buffer.
#[no_mangle]
pub unsafe extern "C" fn xrs_msg_write_string(sb: *mut sizebuf_t, s: *const c_char) {
    if s.is_null() || *s == 0 {
        return put(&mut *sb, [0]);
    }
    let len = CStr::from_ptr(s).count_bytes() + 1;
    copy_nonoverlapping(s as *const u8, get_space(&mut *sb, len as c_int), len);
}

/// MSG_WriteUnterminatedString
///
/// # Safety
/// As `xrs_msg_write_string`.
#[no_mangle]
pub unsafe extern "C" fn xrs_msg_write_unterminated_string(sb: *mut sizebuf_t, s: *const c_char) {
    if s.is_null() || *s == 0 {
        return;
    }
    let len = CStr::from_ptr(s).count_bytes();
    copy_nonoverlapping(s as *const u8, get_space(&mut *sb, len as c_int), len);
}

/// MSG_WriteCoord
///
/// # Safety
/// `sb` is a valid buffer (see `get_space`).
#[no_mangle]
pub unsafe extern "C" fn xrs_msg_write_coord(sb: *mut sizebuf_t, f: f32, protocol: Protocol) {
    coord(&mut *sb, f, coord_of(protocol));
}

/// MSG_WriteVector. Without room for all three, each component overflows on its own, as in the C.
///
/// # Safety
/// `sb` is a valid buffer (see `get_space`); `v` points to 3 floats that are not part of the buffer.
#[no_mangle]
pub unsafe extern "C" fn xrs_msg_write_vector(sb: *mut sizebuf_t, v: *const f32, protocol: Protocol) {
    let sb = &mut *sb;
    let kind = coord_of(protocol);
    // room for all three: one bounds check
    if kind == Coord::F32 && sb.maxsize.wrapping_sub(sb.cursize) >= 12 {
        let out = get_space(sb, 12) as *mut [u8; 4];
        for i in 0..3 {
            out.add(i).write((*v.add(i)).to_le_bytes());
        }
        return;
    }
    for i in 0..3 {
        coord(sb, *v.add(i), kind);
    }
}

/// MSG_WriteAngle
///
/// # Safety
/// `sb` is a valid buffer (see `get_space`).
#[no_mangle]
pub unsafe extern "C" fn xrs_msg_write_angle(sb: *mut sizebuf_t, f: f32, protocol: Protocol) {
    let sb = &mut *sb;
    if angle_is_byte(protocol) {
        put(sb, [q_rint(f as f64 * (256.0 / 360.0)) as u8]);
    } else {
        short(sb, q_rint(f as f64 * (65536.0 / 360.0)));
    }
}
