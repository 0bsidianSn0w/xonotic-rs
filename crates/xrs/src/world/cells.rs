// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk) and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/world.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.


//! Which cells of the grid a box is in.
//!
//! The C rounds with floor() and casts to int, which on x86 turns NaN and everything too large for an int into INT_MIN.
//! That is visible in the game: such a maximum is left of the grid, so a search with it finds only what is in the
//! outside list. Both versions here do the same on every target.

use crate::v4::{c_int, V4};

/// cells per axis
pub const GRID: i32 = 128;

/// columns x0..x1 and rows y0..y1, not limited to the grid; may be empty or inverted
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cells {
    pub x0: i32,
    pub y0: i32,
    pub x1: i32,
    pub y1: i32,
}

impl Cells {
    /// the cells that a box touches; third and fourth lanes are ignored
    #[inline(always)]
    pub fn of_box(mins: V4, maxs: V4, bias: &[f32; 3], scale: &[f32; 3]) -> Cells {
        #[cfg(target_arch = "x86_64")]
        let [x0, y0, x1, y1] = sse2::floors(mins.array(), maxs.array(), bias, scale);
        #[cfg(not(target_arch = "x86_64"))]
        let [x0, y0, x1, y1] = floors(mins.array(), maxs.array(), bias, scale);
        // INT_MIN is the lowest result, INT_MAX is not one: this never wraps
        Cells { x0, y0, x1: x1 + 1, y1: y1 + 1 }
    }

    /// the part inside the grid
    #[inline(always)]
    pub fn clamped(self) -> Cells {
        Cells { x0: self.x0.max(0), y0: self.y0.max(0), x1: self.x1.min(GRID), y1: self.y1.min(GRID) }
    }

    /// whether an entity with these cells is linked into them, not into the outside list
    #[inline(always)]
    pub fn fit(&self, most: i32) -> bool {
        // the C's int overflow wraps: the ends can be INT_MIN + 1 while the starts are large
        let count = self.x1.wrapping_sub(self.x0).wrapping_mul(self.y1.wrapping_sub(self.y0));
        self.x0 >= 0 && self.x1 <= GRID && self.y0 >= 0 && self.y1 <= GRID && count <= most
    }
}

/// `floor((v + bias) * scale)` as int, for x and y of the minimum and then of the maximum
pub fn floors(mins: [f32; 4], maxs: [f32; 4], bias: &[f32; 3], scale: &[f32; 3]) -> [i32; 4] {
    let cell = |v: f32, axis: usize| floor((v + bias[axis]) * scale[axis]);
    [cell(mins[0], 0), cell(mins[1], 1), cell(maxs[0], 0), cell(maxs[1], 1)]
}

fn floor(v: f32) -> i32 {
    let whole = c_int(v);
    whole - (whole != i32::MIN && whole as f32 > v) as i32
}

#[cfg(target_arch = "x86_64")]
pub mod sse2 {
    use core::arch::x86_64::*;

    /// the same as [`super::floors`], all four at once
    #[inline(always)]
    pub fn floors(mins: [f32; 4], maxs: [f32; 4], bias: &[f32; 3], scale: &[f32; 3]) -> [i32; 4] {
        // SAFETY: SSE2 is part of x86-64, and all loads and stores are inside the arrays
        unsafe {
            let twice = |v: &[f32; 3]| _mm_castpd_ps(_mm_load1_pd(v.as_ptr().cast()));
            let v = _mm_movelh_ps(_mm_loadu_ps(mins.as_ptr()), _mm_loadu_ps(maxs.as_ptr()));
            let v = _mm_mul_ps(_mm_add_ps(v, twice(bias)), twice(scale));
            let whole = _mm_cvttps_epi32(v);
            // one less where the conversion rounded up, but INT_MIN (out of range) stays
            let up = _mm_castps_si128(_mm_cmplt_ps(v, _mm_cvtepi32_ps(whole)));
            let up = _mm_andnot_si128(_mm_cmpeq_epi32(whole, _mm_set1_epi32(i32::MIN)), up);
            let mut out = [0i32; 4];
            _mm_storeu_si128(out.as_mut_ptr().cast(), _mm_add_epi32(whole, up));
            out
        }
    }
}
