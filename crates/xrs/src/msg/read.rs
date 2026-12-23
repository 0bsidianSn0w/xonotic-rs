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

//! Reading strings, byte runs, coordinates and angles.

use super::buffer::take;
use super::{angle_is_byte, coord_of, Coord, Protocol};
use crate::sys::sizebuf_t;
use core::ffi::{c_char, c_int, c_void};
use core::ptr::copy_nonoverlapping;

extern "C" {
    fn memchr(s: *const c_void, c: c_int, n: usize) -> *const c_void;
}

/// MSG_ReadLittleShort: -1 past the end
#[inline(always)]
pub(crate) unsafe fn short(sb: &mut sizebuf_t) -> i16 {
    take(sb).map_or(-1, i16::from_le_bytes)
}

#[inline(always)]
unsafe fn coord(sb: &mut sizebuf_t, kind: Coord) -> f32 {
    match kind {
        Coord::I13 => short(sb) as f32 * 0.125, // exact, so the C's double product rounds to the same
        Coord::I16 => short(sb) as f32,
        Coord::F32 => take(sb).map_or(-1.0, f32::from_le_bytes),
    }
}

/// MSG_ReadString and MSG_ReadString_len: reads up to and including the next NUL (or to the end, setting badread),
/// stores what fits in `string` with a terminator, and returns the stored length.
///
/// # Safety
/// `sb` is a valid message (see `take`); `string` has room for `maxstring` bytes (may be null if that is 0) and
/// is not part of the message.
#[no_mangle]
pub unsafe extern "C" fn xrs_msg_read_string(sb: *mut sizebuf_t, string: *mut c_char, maxstring: usize) -> usize {
    let sb = &mut *sb;
    let left = sb.cursize.wrapping_sub(sb.readcount);
    let mut len = 0;
    if left > 0 {
        let start = sb.data.add(sb.readcount as usize) as *const u8;
        let nul = memchr(start as *const c_void, 0, left as usize) as *const u8;
        if nul.is_null() {
            len = left as usize;
            sb.readcount += left;
            sb.badread = true;
        } else {
            len = nul.offset_from(start) as usize;
            sb.readcount += len as c_int + 1;
        }
        len = len.min(maxstring.saturating_sub(1));
        copy_nonoverlapping(start, string as *mut u8, len);
    } else {
        sb.badread = true;
    }
    if maxstring != 0 {
        *string.add(len) = 0;
    }
    len
}

/// MSG_ReadBytes. The C's behaviour at the end of the message is kept: the read that fails still stores a 0 and
/// counts, and nothing at all is read if badread was already set.
///
/// # Safety
/// `sb` is a valid message (see `take`); `out` has room for `numbytes` bytes and is not part of the message.
#[no_mangle]
pub unsafe extern "C" fn xrs_msg_read_bytes(sb: *mut sizebuf_t, numbytes: usize, out: *mut u8) -> usize {
    let sb = &mut *sb;
    if numbytes == 0 || sb.badread {
        return 0;
    }
    let left = sb.cursize.wrapping_sub(sb.readcount).max(0) as usize;
    let n = numbytes.min(left);
    if n > 0 {
        copy_nonoverlapping(sb.data.add(sb.readcount as usize) as *const u8, out, n);
        sb.readcount += n as c_int;
    }
    if n == numbytes {
        return n;
    }
    *out.add(n) = 0;
    sb.badread = true;
    n + 1
}

/// MSG_ReadCoord
///
/// # Safety
/// `sb` is a valid message (see `take`).
#[no_mangle]
pub unsafe extern "C" fn xrs_msg_read_coord(sb: *mut sizebuf_t, protocol: Protocol) -> f32 {
    coord(&mut *sb, coord_of(protocol))
}

/// MSG_ReadVector. Each component fails on its own, as in the C (the ones that fit are still read).
///
/// # Safety
/// `sb` is a valid message (see `take`); `v` has room for 3 floats and is not part of the message.
#[no_mangle]
pub unsafe extern "C" fn xrs_msg_read_vector(sb: *mut sizebuf_t, v: *mut f32, protocol: Protocol) {
    let sb = &mut *sb;
    let kind = coord_of(protocol);
    // all three there: one bounds check
    if kind == Coord::F32 && sb.cursize.wrapping_sub(sb.readcount) >= 12 {
        let src = sb.data.add(sb.readcount as usize) as *const [u8; 4];
        sb.readcount += 12;
        for i in 0..3 {
            *v.add(i) = f32::from_le_bytes(src.add(i).read());
        }
        return;
    }
    for i in 0..3 {
        *v.add(i) = coord(sb, kind);
    }
}

/// MSG_ReadAngle
///
/// # Safety
/// `sb` is a valid message (see `take`).
#[no_mangle]
pub unsafe extern "C" fn xrs_msg_read_angle(sb: *mut sizebuf_t, protocol: Protocol) -> f32 {
    let sb = &mut *sb;
    if angle_is_byte(protocol) {
        (take(sb).map_or(-1, i8::from_le_bytes) as f64 * (360.0 / 256.0)) as f32
    } else {
        (short(sb) as f64 * (360.0 / 65536.0)) as f32
    }
}
