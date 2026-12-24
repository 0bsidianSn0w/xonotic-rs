// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk) and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/snd_main.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! C's conversions from float to integer as x86-64 compilers make them: a value that doesn't fit gives a fixed
//! result there, while Rust's `as` gives the nearest one. On other targets `as` does what C does.

pub(super) use crate::v4::c_int;

/// `(int)` of a double: i32::MIN if it doesn't fit
#[inline(always)]
pub(super) fn c_int_f64(x: f64) -> i32 {
    #[cfg(target_arch = "x86_64")]
    unsafe {
        use core::arch::x86_64::*;
        _mm_cvttsd_si32(_mm_set_sd(x))
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        x as i32
    }
}

/// `(unsigned int)` of a double: the low half of the 64-bit integer, so a negative value wraps
#[inline(always)]
pub(super) fn c_uint_f64(x: f64) -> u32 {
    #[cfg(target_arch = "x86_64")]
    unsafe {
        use core::arch::x86_64::*;
        _mm_cvttsd_si64(_mm_set_sd(x)) as u32
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        x as u32
    }
}
