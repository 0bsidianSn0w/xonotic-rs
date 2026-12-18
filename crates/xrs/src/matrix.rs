// Copyright (C) 2002-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent) and eihrul
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/matrixlib.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! The parts of engine/matrixlib.c the Rust ports use, exact (row-major `m[row][col]`, translation in column 3,
//! as the engine's default, non-OpenGL orientation). The C keeps its own copies for C callers (inlined by LTO).

/// `matrix4x4_t`
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Matrix4x4 {
    pub m: [[f32; 4]; 4],
}

impl Matrix4x4 {
    /// `Matrix4x4_Transform`
    #[inline]
    pub fn transform(&self, v: &[f32; 3]) -> [f32; 3] {
        let m = &self.m;
        [
            v[0] * m[0][0] + v[1] * m[0][1] + v[2] * m[0][2] + m[0][3],
            v[0] * m[1][0] + v[1] * m[1][1] + v[2] * m[1][2] + m[1][3],
            v[0] * m[2][0] + v[1] * m[2][1] + v[2] * m[2][2] + m[2][3],
        ]
    }

    /// `Matrix4x4_TransformPositivePlane`: a plane (normal x y z, distance d) through a rotation and translation
    #[inline]
    pub fn transform_positive_plane(&self, x: f32, y: f32, z: f32, d: f32) -> [f32; 4] {
        let m = &self.m;
        // float sum, sqrt in double, stored as float
        let scale = ((m[0][0] * m[0][0] + m[0][1] * m[0][1] + m[0][2] * m[0][2]) as f64).sqrt() as f32;
        let iscale = 1.0f32 / scale;
        let o0 = (x * m[0][0] + y * m[0][1] + z * m[0][2]) * iscale;
        let o1 = (x * m[1][0] + y * m[1][1] + z * m[1][2]) * iscale;
        let o2 = (x * m[2][0] + y * m[2][1] + z * m[2][2]) * iscale;
        let o3 = d * scale + (o0 * m[0][3] + o1 * m[1][3] + o2 * m[2][3]);
        [o0, o1, o2, o3]
    }
}
