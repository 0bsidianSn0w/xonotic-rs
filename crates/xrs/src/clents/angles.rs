// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk) and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/mathlib.c (AngleVectors, AnglesFromVectors) and common.c (Com_CalcRoll) of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Euler angles (degrees: pitch, yaw, roll) to direction vectors and back. The trigonometry is in double, results are
//! stored as float, as in the C.

use crate::particles::verts::sin_cos;

const DEG2RAD: f64 = core::f64::consts::PI * 2.0 / 360.0;

/// AngleVectors for the forward and up vectors
#[inline]
pub(crate) fn forward_up(angles: &[f32; 3]) -> ([f32; 3], [f32; 3]) {
    let (sy, cy) = sin_cos(angles[1] as f64 * DEG2RAD);
    let (sp, cp) = sin_cos(angles[0] as f64 * DEG2RAD);
    let forward = [(cp * cy) as f32, (cp * sy) as f32, (-sp) as f32];
    let up = if angles[2] != 0.0 {
        let (sr, cr) = sin_cos(angles[2] as f64 * DEG2RAD);
        [(cr * sp * cy + -sr * -sy) as f32, (cr * sp * sy + -sr * cy) as f32, (cr * cp) as f32]
    } else {
        [(sp * cy) as f32, (sp * sy) as f32, cp as f32]
    };
    (forward, up)
}

/// AngleVectors for the right vector
#[inline]
pub(crate) fn right(angles: &[f32; 3]) -> [f32; 3] {
    let (sy, cy) = sin_cos(angles[1] as f64 * DEG2RAD);
    if angles[2] != 0.0 {
        let (sp, cp) = sin_cos(angles[0] as f64 * DEG2RAD);
        let (sr, cr) = sin_cos(angles[2] as f64 * DEG2RAD);
        [(-(sr * sp * cy + cr * -sy)) as f32, (-(sr * sp * sy + cr * cy)) as f32, (-(sr * cp)) as f32]
    } else {
        [sy as f32, (-cy) as f32, 0.0]
    }
}

/// AnglesFromVectors, with an up vector and without flipping the pitch
#[inline]
pub(crate) fn from_vectors(forward: &[f32; 3], up: &[f32; 3]) -> [f32; 3] {
    use core::f64::consts::PI;
    let mut angles = if forward[0] == 0.0 && forward[1] == 0.0 {
        if forward[2] > 0.0 {
            [(-PI * 0.5) as f32, ((-up[1]) as f64).atan2((-up[0]) as f64) as f32, 0.0]
        } else {
            [(PI * 0.5) as f32, (up[1] as f64).atan2(up[0] as f64) as f32, 0.0]
        }
    } else {
        let yaw = (forward[1] as f64).atan2(forward[0] as f64) as f32;
        let flat = ((forward[0] * forward[0] + forward[1] * forward[1]) as f64).sqrt();
        let pitch = (-(forward[2] as f64).atan2(flat)) as f32;
        // the angles are floats already here, and so are their sines
        let (sp, cp) = sin_cos(pitch as f64);
        let (sy, cy) = sin_cos(yaw as f64);
        let (sp, cp, sy, cy) = (sp as f32, cp as f32, sy as f32, cy as f32);
        let tleft = [-sy, cy, 0.0];
        let tup = [sp * cy, sp * sy, cp];
        [pitch, yaw, (-(dot(up, &tleft) as f64).atan2(dot(up, &tup) as f64)) as f32]
    };
    for a in &mut angles {
        *a = (*a as f64 * (180.0 / PI)) as f32;
        if *a < 0.0 {
            *a += 360.0;
        }
    }
    angles
}

#[inline(always)]
pub(crate) fn dot(a: &[f32; 3], b: &[f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// Com_CalcRoll: how far a player leans into a sideways movement
pub(crate) fn calc_roll(angles: &[f32; 3], velocity: &[f32; 3], rollangle: f32, rollspeed: f32) -> f32 {
    let side = dot(velocity, &right(angles));
    let sign = if side < 0.0 { -1.0 } else { 1.0 };
    let side = side.abs();
    (if side < rollspeed { side * rollangle / rollspeed } else { rollangle }) * sign
}
