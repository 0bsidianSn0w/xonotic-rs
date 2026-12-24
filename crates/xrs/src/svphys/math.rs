// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), bones_was_here, David Knapp (Cloudwalk) and dresk
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/mathlib.h and mathlib.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Vectors and angles with the precision of the C's macros: float unless something in the expression is a double.

pub use crate::v4::c_int as int;
use crate::particles::verts::sin_cos;
use crate::sys::trace_t;

pub type V3 = [f32; 3];

#[inline(always)]
pub fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
#[inline(always)]
pub fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
#[inline(always)]
pub fn neg(a: V3) -> V3 {
    [-a[0], -a[1], -a[2]]
}
#[inline(always)]
pub fn dot(a: V3, b: V3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
#[inline(always)]
pub fn cross(a: V3, b: V3) -> V3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
#[inline(always)]
pub fn scale(a: V3, s: f32) -> V3 {
    [a[0] * s, a[1] * s, a[2] * s]
}
/// VectorMA with a float
#[inline(always)]
pub fn ma(a: V3, s: f32, b: V3) -> V3 {
    [a[0] + s * b[0], a[1] + s * b[1], a[2] + s * b[2]]
}
/// VectorMA with a double (sv.frametime), rounded to float at the end
#[inline(always)]
pub fn ma_double(a: V3, s: f64, b: V3) -> V3 {
    let f = |i: usize| (a[i] as f64 + s * b[i] as f64) as f32;
    [f(0), f(1), f(2)]
}
/// VectorCompare
#[inline(always)]
pub fn same(a: V3, b: V3) -> bool {
    a[0] == b[0] && a[1] == b[1] && a[2] == b[2]
}
/// any of the three is not 0 (a NaN isn't)
#[inline(always)]
pub fn nonzero(a: V3) -> bool {
    a[0] != 0.0 || a[1] != 0.0 || a[2] != 0.0
}
/// VectorNormalize
#[inline]
pub fn normalize(v: V3) -> V3 {
    let mut ilength = dot(v, v);
    if ilength != 0.0 {
        ilength = (1.0 / (ilength as f64).sqrt()) as f32;
    }
    scale(v, ilength)
}
/// BoxesOverlap
#[inline(always)]
pub fn overlap(amins: V3, amaxs: V3, bmins: V3, bmaxs: V3) -> bool {
    amins[0] <= bmaxs[0] && amaxs[0] >= bmins[0] && amins[1] <= bmaxs[1] && amaxs[1] >= bmins[1] && amins[2] <= bmaxs[2] && amaxs[2] >= bmins[2]
}

/// the C's min and max: the second one if one is a NaN
#[inline(always)]
pub fn min<T: PartialOrd>(a: T, b: T) -> T {
    if a < b { a } else { b }
}
#[inline(always)]
pub fn max<T: PartialOrd>(a: T, b: T) -> T {
    if a > b { a } else { b }
}

#[inline(always)]
pub fn to_v3(v: [f64; 3]) -> V3 {
    [v[0] as f32, v[1] as f32, v[2] as f32]
}
/// trace.plane.normal
#[inline(always)]
pub fn normal(trace: &trace_t) -> V3 {
    // SAFETY: both sides of the union are four floats
    let n = unsafe { trace.plane.normal_and_dist };
    [n[0], n[1], n[2]]
}

/// An angle to 0..360: `a -= 360.0 * floor(a * (1.0 / 360.0))`
#[inline]
pub fn wrap_degrees(a: f32) -> f32 {
    (a as f64 - 360.0 * (a as f64 * (1.0 / 360.0)).floor()) as f32
}
/// ANGLEMOD, which divides instead
#[inline]
pub fn anglemod(a: f64) -> f32 {
    (a - 360.0 * (a / 360.0).floor()) as f32
}

pub struct Axes {
    pub forward: V3,
    pub left: V3,
    pub up: V3,
    /// not always the exact negative of left: 0 stays 0
    pub right: V3,
}

/// AngleVectorsFLU and AngleVectors
pub fn angle_vectors(angles: V3) -> Axes {
    const DEG2RAD: f64 = core::f64::consts::PI * 2.0 / 360.0;
    let f = |v: [f64; 3]| to_v3(v);
    let (sy, cy) = sin_cos(angles[1] as f64 * DEG2RAD);
    let (sp, cp) = sin_cos(angles[0] as f64 * DEG2RAD);
    let forward = f([cp * cy, cp * sy, -sp]);
    if angles[2] != 0.0 {
        let (sr, cr) = sin_cos(angles[2] as f64 * DEG2RAD);
        let left = f([sr * sp * cy + cr * -sy, sr * sp * sy + cr * cy, sr * cp]);
        let up = f([cr * sp * cy + -sr * -sy, cr * sp * sy + -sr * cy, cr * cp]);
        Axes { forward, left, up, right: neg(left) }
    } else {
        Axes { forward, left: f([-sy, cy, 0.0]), up: f([sp * cy, sp * sy, cp]), right: f([sy, -cy, 0.0]) }
    }
}
