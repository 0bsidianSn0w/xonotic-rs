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

use crate::cltrace::c_int;
use crate::particles::verts::sin_cos;

const DEG2RAD: f64 = core::f64::consts::PI * 2.0 / 360.0;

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

    pub const IDENTITY: Self = Self { m: [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 0.0, 1.0]] };

    /// `Matrix4x4_Concat`: `self` * `b`
    #[inline]
    pub fn concat(&self, b: &Self) -> Self {
        let mut out = [[0.0f32; 4]; 4];
        for (o, a) in out.iter_mut().zip(&self.m) {
            // a whole row at a time; each element sums its four products in the C's order
            for c in 0..4 {
                o[c] = a[0] * b.m[0][c] + a[1] * b.m[1][c] + a[2] * b.m[2][c] + a[3] * b.m[3][c];
            }
        }
        Self { m: out }
    }

    /// `Matrix4x4_CreateFromQuakeEntity`
    #[inline]
    pub fn from_quake_entity(o: [f32; 3], a: [f32; 3], scale: f32) -> Self {
        let [pitch, yaw, roll] = a.map(|x| x as f64);
        let scale = scale as f64;
        // the C leaves out the sines of angles that are 0; with them exactly 0 and 1 some zeros would only change
        // their sign, but the sign is part of the result
        let r: [[f64; 3]; 3] = if roll != 0.0 {
            let (sy, cy) = sin_cos(yaw * DEG2RAD);
            let (sp, cp) = sin_cos(pitch * DEG2RAD);
            let (sr, cr) = sin_cos(roll * DEG2RAD);
            [
                [cp * cy, sr * sp * cy + cr * -sy, cr * sp * cy + -sr * -sy],
                [cp * sy, sr * sp * sy + cr * cy, cr * sp * sy + -sr * cy],
                [-sp, sr * cp, cr * cp],
            ]
        } else if pitch != 0.0 {
            let (sy, cy) = sin_cos(yaw * DEG2RAD);
            let (sp, cp) = sin_cos(pitch * DEG2RAD);
            [[cp * cy, -sy, sp * cy], [cp * sy, cy, sp * sy], [-sp, 0.0, cp]]
        } else if yaw != 0.0 {
            let (sy, cy) = sin_cos(yaw * DEG2RAD);
            [[cy, -sy, 0.0], [sy, cy, 0.0], [0.0, 0.0, 1.0]]
        } else {
            [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]
        };
        // the C stores plain zeros, not 0 * scale: scales are never negative or infinite in networked entities (a
        // byte / 16), so that is the same
        let row = |i: usize| [(r[i][0] * scale) as f32, (r[i][1] * scale) as f32, (r[i][2] * scale) as f32, o[i]];
        Self { m: [row(0), row(1), row(2), [0.0, 0.0, 0.0, 1.0]] }
    }

    /// `Matrix4x4_Invert_Simple`: the inverse of a rotation, uniform scale and translation
    #[inline]
    pub fn invert_simple(&self) -> Self {
        let m = &self.m;
        let scale = 1.0 / (m[0][0] * m[0][0] + m[0][1] * m[0][1] + m[0][2] * m[0][2]) as f64;
        let mut out = Self::IDENTITY;
        for (i, o) in out.m.iter_mut().enumerate().take(3) {
            for (j, v) in o.iter_mut().enumerate().take(3) {
                *v = (m[j][i] as f64 * scale) as f32;
            }
            o[3] = -(m[0][3] * o[0] + m[1][3] * o[1] + m[2][3] * o[2]);
        }
        out
    }

    /// `Matrix4x4_OriginFromMatrix`
    #[inline]
    pub fn origin(&self) -> [f32; 3] {
        [self.m[0][3], self.m[1][3], self.m[2][3]]
    }

    /// `Matrix4x4_ScaleFromMatrix`
    #[inline]
    pub fn scale(&self) -> f64 {
        let r = &self.m[0];
        ((r[0] * r[0] + r[1] * r[1] + r[2] * r[2]) as f64).sqrt()
    }

    /// `Matrix4x4_Scale` with an originscale of 1
    #[inline]
    pub fn scale_rotation(&mut self, scale: f64) {
        for row in &mut self.m[..3] {
            for v in &mut row[..3] {
                *v = (*v as f64 * scale) as f32;
            }
        }
    }

    /// `Matrix4x4_ToOrigin3Quat4Float`
    #[inline]
    pub fn to_origin_quat(&self) -> ([f32; 3], [f32; 4]) {
        let m = &self.m;
        // the C takes the root in double and stores a float, which rounds the same as a float root
        let trace = m[0][0] + m[1][1] + m[2][2];
        let q = if trace > 0.0 {
            let r = (1.0 + trace).sqrt();
            let inv = 0.5 / r;
            [(m[2][1] - m[1][2]) * inv, (m[0][2] - m[2][0]) * inv, (m[1][0] - m[0][1]) * inv, 0.5 * r]
        } else if m[0][0] > m[1][1] && m[0][0] > m[2][2] {
            let r = (1.0 + m[0][0] - m[1][1] - m[2][2]).sqrt();
            let inv = 0.5 / r;
            [0.5 * r, (m[1][0] + m[0][1]) * inv, (m[0][2] + m[2][0]) * inv, (m[2][1] - m[1][2]) * inv]
        } else if m[1][1] > m[2][2] {
            let r = (1.0 + m[1][1] - m[0][0] - m[2][2]).sqrt();
            let inv = 0.5 / r;
            [(m[1][0] + m[0][1]) * inv, 0.5 * r, (m[2][1] + m[1][2]) * inv, (m[0][2] - m[2][0]) * inv]
        } else {
            let r = (1.0 + m[2][2] - m[0][0] - m[1][1]).sqrt();
            let inv = 0.5 / r;
            [(m[0][2] + m[2][0]) * inv, (m[2][1] + m[1][2]) * inv, 0.5 * r, (m[1][0] - m[0][1]) * inv]
        };
        (self.origin(), q)
    }

    /// `Matrix4x4_ToBonePose7s`: origin times `origininvscale`, and the unit quaternion with a negative w, as shorts
    #[inline]
    pub fn to_bone_pose7s(&self, origininvscale: f32) -> [i16; 7] {
        let (o, q) = self.to_origin_quat();
        let mut quatscale = q[0] * q[0] + q[1] * q[1] + q[2] * q[2] + q[3] * q[3];
        if quatscale != 0.0 {
            let k: f32 = if q[3] >= 0.0 { -32767.0 } else { 32767.0 };
            quatscale = (k as f64 / (quatscale as f64).sqrt()) as f32;
        }
        // C's float to short: through int, keeping the low half
        let s = |f: f32| c_int(f) as i16;
        [s(o[0] * origininvscale), s(o[1] * origininvscale), s(o[2] * origininvscale), s(q[0] * quatscale), s(q[1] * quatscale), s(q[2] * quatscale), s(q[3] * quatscale)]
    }
}
