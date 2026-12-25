// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk) and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/mathlib.h and com_msg.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Number conversions and vector macros as the engine's C compiles them, and the writer for messages.

use super::edict::V3;
use crate::msg::buffer::{get_space, put, take};
use crate::msg::write::{c_int_f64, q_rint, short, xrs_msg_write_angle, xrs_msg_write_coord, xrs_msg_write_string};
use crate::sys::sizebuf_t;
use core::ffi::{c_char, c_int};

pub(super) use crate::clents::{boundd, boundf};
pub use crate::mesh::c_uint as uint;
pub(super) use crate::msg::write::c_int_f64 as int_f64;

/// (int)f, INT_MIN for what doesn't fit
#[inline(always)]
pub fn int(f: f32) -> c_int {
    #[cfg(target_arch = "x86_64")]
    // SAFETY: SSE2 is part of x86-64
    unsafe {
        use core::arch::x86_64::{_mm_cvttss_si32, _mm_set_ss};
        _mm_cvttss_si32(_mm_set_ss(f))
    }
    #[cfg(not(target_arch = "x86_64"))]
    crate::cltrace::c_int(f)
}

/// the C's min: b if either is NaN
#[inline(always)]
pub fn minf(a: f32, b: f32) -> f32 {
    if a < b { a } else { b }
}
#[inline(always)]
pub fn maxf(a: f32, b: f32) -> f32 {
    if a > b { a } else { b }
}
#[inline(always)]
pub fn mind(a: f64, b: f64) -> f64 {
    if a < b { a } else { b }
}
#[inline(always)]
pub fn maxd(a: f64, b: f64) -> f64 {
    if a > b { a } else { b }
}
/// bound(min, num, max) of integers, for any min and max
#[inline(always)]
pub fn bound(min: c_int, num: c_int, max: c_int) -> c_int {
    if num >= min {
        if num < max { num } else { max }
    } else {
        min
    }
}
/// an integer as a byte, limited to 0-255
#[inline(always)]
pub fn byte(i: c_int) -> u8 {
    i.clamp(0, 255) as u8
}

#[inline(always)]
pub fn dot(a: &V3, b: &V3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
#[inline(always)]
pub fn add(a: &V3, b: &V3) -> V3 {
    core::array::from_fn(|i| a[i] + b[i])
}
/// VectorMA
#[inline(always)]
pub fn ma(a: &V3, scale: f32, b: &V3) -> V3 {
    core::array::from_fn(|i| a[i] + scale * b[i])
}
#[inline(always)]
pub fn scale(a: &V3, s: f32) -> V3 {
    a.map(|x| x * s)
}
/// VectorMAM(0.5f, a, 0.5f, b)
#[inline(always)]
pub fn middle(a: &V3, b: &V3) -> V3 {
    core::array::from_fn(|i| 0.5 * a[i] + 0.5 * b[i])
}

/// A message being written. An overflow is handled as in the C (SZ_GetSpace).
#[derive(Clone, Copy)]
pub struct Out(pub *mut sizebuf_t);

/// Every method needs a valid buffer.
#[allow(clippy::missing_safety_doc)]
impl Out {
    /// MSG_WriteByte, MSG_WriteChar: the low 8 bits
    #[inline(always)]
    pub unsafe fn byte(self, v: c_int) {
        put(&mut *self.0, [v as u8]);
    }
    #[inline(always)]
    pub unsafe fn short(self, v: c_int) {
        short(&mut *self.0, v);
    }
    #[inline(always)]
    pub unsafe fn long(self, v: c_int) {
        put(&mut *self.0, v.to_le_bytes());
    }
    #[inline(always)]
    pub unsafe fn float(self, v: f32) {
        put(&mut *self.0, v.to_le_bytes());
    }
    #[inline(always)]
    pub unsafe fn string(self, s: *const c_char) {
        xrs_msg_write_string(self.0, s);
    }
    #[inline(always)]
    pub unsafe fn coord(self, v: f32, protocol: c_int) {
        xrs_msg_write_coord(self.0, v, protocol as _);
    }
    #[inline(always)]
    pub unsafe fn angle(self, v: f32, protocol: c_int) {
        xrs_msg_write_angle(self.0, v, protocol as _);
    }
    /// MSG_WriteAngle16i
    #[inline(always)]
    pub unsafe fn angle16(self, v: f32) {
        self.short(q_rint(v as f64 * (65536.0 / 360.0)));
    }
    /// MSG_WriteCoord16i
    #[inline(always)]
    pub unsafe fn coord16(self, v: f32) {
        self.short(q_rint(v as f64));
    }
    /// SZ_Write; `data` is not part of the buffer
    #[inline(always)]
    pub unsafe fn bytes(self, data: *const u8, len: c_int) {
        core::ptr::copy_nonoverlapping(data, get_space(&mut *self.0, len), len as usize);
    }
    #[inline(always)]
    pub unsafe fn size(self) -> c_int {
        (*self.0).cursize
    }
    /// SZ_Clear
    #[inline(always)]
    pub unsafe fn clear(self) {
        (*self.0).cursize = 0;
    }
}

/// A message being read. Reads past the end set badread.
#[derive(Clone, Copy)]
pub struct In(pub *mut sizebuf_t);

/// Every method needs a valid buffer.
#[allow(clippy::missing_safety_doc)]
impl In {
    /// MSG_ReadByte: -1 past the end
    #[inline(always)]
    pub unsafe fn byte(self) -> c_int {
        take(&mut *self.0).map_or(-1, |[b]| b as c_int)
    }
    #[inline(always)]
    pub unsafe fn short(self) -> i16 {
        crate::msg::read::short(&mut *self.0)
    }
    #[inline(always)]
    pub unsafe fn long(self) -> c_int {
        take(&mut *self.0).map_or(-1, i32::from_le_bytes)
    }
    #[inline(always)]
    pub unsafe fn float(self) -> f32 {
        take(&mut *self.0).map_or(-1.0, f32::from_le_bytes)
    }
    /// MSG_ReadAngle8i
    #[inline(always)]
    pub unsafe fn angle8(self) -> f32 {
        (self.byte() as i8 as f64 * (360.0 / 256.0)) as f32
    }
    /// MSG_ReadAngle16i
    #[inline(always)]
    pub unsafe fn angle16(self) -> f32 {
        (self.short() as f64 * (360.0 / 65536.0)) as f32
    }
    #[inline(always)]
    pub unsafe fn bad(self) -> bool {
        (*self.0).badread
    }
}

/// floor((double)x) as an int
#[inline(always)]
pub fn floor_int(x: f32) -> c_int {
    c_int_f64((x as f64).floor())
}

extern "C" {
    fn strcmp(a: *const c_char, b: *const c_char) -> c_int;
}

/// !strcmp(a, b)
#[inline(always)]
pub unsafe fn same(a: *const c_char, b: *const c_char) -> bool {
    strcmp(a, b) == 0
}
