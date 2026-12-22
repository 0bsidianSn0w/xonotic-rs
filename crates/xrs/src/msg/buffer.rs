// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk) and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/common.c (SZ_GetSpace) and engine/com_msg.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! The two primitives of sizebuf_t. Both keep the C's state changes on failure.

use crate::sys::sizebuf_t;
use core::ffi::c_int;

extern "C" {
    /// common.c: the full version, with the overflow handling (Host_Error, or clear the buffer and go on)
    fn SZ_GetSpace(buf: *mut sizebuf_t, length: c_int) -> *mut u8;
}

/// Reads the next N bytes. If fewer are left: None, badread set, readcount unchanged (as the MSG_Read* functions).
///
/// # Safety
/// `sb.data` holds `sb.cursize` readable bytes and `sb.readcount` is not negative.
#[inline(always)]
pub unsafe fn take<const N: usize>(sb: &mut sizebuf_t) -> Option<[u8; N]> {
    // written as a subtraction so that it can't overflow
    if sb.cursize.wrapping_sub(sb.readcount) < N as c_int {
        sb.badread = true;
        return None;
    }
    let bytes = (sb.data.add(sb.readcount as usize) as *const [u8; N]).read_unaligned();
    sb.readcount += N as c_int;
    Some(bytes)
}

/// SZ_GetSpace: room for `length` more bytes. The overflow case is left to the C: it prints, and it may leave by
/// longjmp (Host_Error), which is fine here as no Rust frame above it holds anything to drop.
///
/// # Safety
/// `sb.data` holds `sb.maxsize` writable bytes; `length` is not negative.
#[inline(always)]
pub unsafe fn get_space(sb: &mut sizebuf_t, length: c_int) -> *mut u8 {
    if length > sb.maxsize.wrapping_sub(sb.cursize) {
        return overflow(sb, length);
    }
    let data = sb.data.add(sb.cursize as usize);
    sb.cursize += length;
    data
}

#[cold]
#[inline(never)]
unsafe fn overflow(sb: &mut sizebuf_t, length: c_int) -> *mut u8 {
    SZ_GetSpace(sb, length)
}

/// Appends N bytes.
///
/// # Safety
/// As `get_space`.
#[inline(always)]
pub unsafe fn put<const N: usize>(sb: &mut sizebuf_t, bytes: [u8; N]) {
    (get_space(sb, N as c_int) as *mut [u8; N]).write_unaligned(bytes);
}
