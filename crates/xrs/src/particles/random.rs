// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk) and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/cl_particles.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! The C library's rand() as cl_particles.c uses it. The game shares its sequence, so every port here makes the same
//! calls in the same order. Where the C has several in one argument list, gcc evaluates them from the last argument
//! to the first; the functions here that make several calls say in which order.

use core::ffi::c_int;

extern "C" {
    pub fn rand() -> c_int;
}
#[cfg(windows)]
const RAND_MAX: f64 = 32767.0;
#[cfg(not(windows))]
const RAND_MAX: f64 = 2147483647.0;

/// lhrandom of mathlib.h: `min` + (0..1) * `range`
#[inline]
pub unsafe fn lhrandom(min: f64, range: f64) -> f64 {
    (rand() as f64 + 0.5) / (RAND_MAX + 1.0) * range + min
}

/// lhrandom(a, b) of two floats, which subtracts them as floats
#[inline(always)]
pub unsafe fn between(a: f32, b: f32) -> f64 {
    lhrandom(a as f64, (b - a) as f64)
}

/// the arguments of a lhrandom call that is repeated
#[derive(Clone, Copy)]
pub struct Range {
    min: f64,
    range: f64,
}

impl Range {
    #[inline(always)]
    pub fn new(a: f32, b: f32) -> Range {
        Range { min: a as f64, range: (b - a) as f64 }
    }
    #[inline(always)]
    pub unsafe fn pick(&self) -> f64 {
        lhrandom(self.min, self.range)
    }
}

/// a point in a box as three arguments of one call have it: z first, x last
#[inline]
pub unsafe fn in_box_zyx(mins: &[f32; 3], maxs: &[f32; 3]) -> [f32; 3] {
    let z = between(mins[2], maxs[2]) as f32;
    let y = between(mins[1], maxs[1]) as f32;
    let x = between(mins[0], maxs[0]) as f32;
    [x, y, z]
}

/// VectorRandom: a point in the unit sphere, x first
#[inline]
pub unsafe fn in_sphere() -> [f32; 3] {
    loop {
        let x = lhrandom(-1.0, 2.0) as f32;
        let y = lhrandom(-1.0, 2.0) as f32;
        let z = lhrandom(-1.0, 2.0) as f32;
        // not `<= 1`: the C goes on only for > 1
        if !(x * x + y * y + z * z > 1.0) {
            return [x, y, z];
        }
    }
}

/// one of the 8 textures from `first` on: tex_smoke[rand()&7] and the like
#[inline(always)]
pub unsafe fn one_of_8(first: c_int) -> c_int {
    first + (rand() & 7)
}
