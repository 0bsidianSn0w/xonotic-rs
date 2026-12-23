// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent) and eihrul
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/matrixlib.c and engine/mathlib.c (R_ConcatTransforms) of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! The matrix functions the loaders and tags need, with the C's mix of float and double. Rows, translation in
//! column 3.

use crate::skelbuild::from_pose7s;
use crate::v4::V4;

pub type M4 = [[f32; 4]; 4];
/// 12 floats, "D3D" order: three rows
pub type M34 = [[f32; 4]; 3];

pub const IDENTITY: M4 = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], LAST];
const LAST: [f32; 4] = [0.0, 0.0, 0.0, 1.0];

/// Matrix4x4_FromArray12FloatD3D
#[inline(always)]
pub fn extend(m: &M34) -> M4 {
    [m[0], m[1], m[2], LAST]
}

/// Matrix4x4_ToArray12FloatD3D
#[inline(always)]
pub fn rows(m: &M4) -> M34 {
    [m[0], m[1], m[2]]
}

/// Matrix4x4_FromBonePose7s
#[inline(always)]
pub fn from_bonepose7s(scale: f32, pose: &[i16; 7]) -> M4 {
    extend(&from_pose7s(scale, pose))
}

/// Matrix4x4_Concat: a * b, the fourth row and column included
#[inline(always)]
pub fn concat(a: &M4, b: &M4) -> M4 {
    let b = [V4::new(b[0]), V4::new(b[1]), V4::new(b[2]), V4::new(b[3])];
    let row = |r: &[f32; 4]| (b[0].scale(r[0]) + b[1].scale(r[1]) + b[2].scale(r[2]) + b[3].scale(r[3])).array();
    [row(&a[0]), row(&a[1]), row(&a[2]), row(&a[3])]
}

/// R_ConcatTransforms
pub fn concat_transforms(a: &M34, b: &M34) -> M34 {
    core::array::from_fn(|i| {
        let r = &a[i];
        core::array::from_fn(|j| {
            let sum = r[0] * b[0][j] + r[1] * b[1][j] + r[2] * b[2][j];
            if j == 3 {
                sum + r[3]
            } else {
                sum
            }
        })
    })
}

/// Matrix4x4_FromOriginQuat with float arguments
pub fn from_origin_quat(o: [f32; 3], q: [f32; 4]) -> M4 {
    from_origin_quat_f64(o, q.map(f64::from))
}

fn from_origin_quat_f64(o: [f32; 3], [x, y, z, w]: [f64; 4]) -> M4 {
    [
        [(1.0 - 2.0 * (y * y + z * z)) as f32, (2.0 * (x * y - z * w)) as f32, (2.0 * (x * z + y * w)) as f32, o[0]],
        [(2.0 * (x * y + z * w)) as f32, (1.0 - 2.0 * (x * x + z * z)) as f32, (2.0 * (y * z - x * w)) as f32, o[1]],
        [(2.0 * (x * z - y * w)) as f32, (2.0 * (y * z + x * w)) as f32, (1.0 - 2.0 * (x * x + y * y)) as f32, o[2]],
        LAST,
    ]
}

/// Matrix4x4_FromDoom3Joint: the quaternion's w is computed from the rest
pub fn from_doom3_joint(o: [f32; 3], r: [f32; 3]) -> M4 {
    let [x, y, z] = r.map(f64::from);
    let w = 1.0 - (x * x + y * y + z * z);
    from_origin_quat_f64(o, [x, y, z, if w > 0.0 { -w.sqrt() } else { 0.0 }])
}

/// Matrix4x4_Invert_Simple: for a rotation, uniform scale and translation
pub fn invert_simple(m: &M4) -> M4 {
    let scale = 1.0 / (m[0][0] * m[0][0] + m[0][1] * m[0][1] + m[0][2] * m[0][2]) as f64;
    let row = |i: usize| {
        let r = [(m[0][i] as f64 * scale) as f32, (m[1][i] as f64 * scale) as f32, (m[2][i] as f64 * scale) as f32];
        [r[0], r[1], r[2], -(m[0][3] * r[0] + m[1][3] * r[1] + m[2][3] * r[2])]
    };
    [row(0), row(1), row(2), LAST]
}

/// Matrix4x4_ToBonePose7s of a matrix given by its rows
pub fn to_bonepose7s(m: &M34, origininvscale: f32) -> [i16; 7] {
    // Matrix4x4_ToOrigin3Quat4Float
    let root = |a: f32| (a as f64).sqrt() as f32;
    let trace = m[0][0] + m[1][1] + m[2][2];
    let q = if trace > 0.0 {
        let r = root(1.0 + trace);
        let inv = 0.5 / r;
        [(m[2][1] - m[1][2]) * inv, (m[0][2] - m[2][0]) * inv, (m[1][0] - m[0][1]) * inv, 0.5 * r]
    } else if m[0][0] > m[1][1] && m[0][0] > m[2][2] {
        let r = root(1.0 + m[0][0] - m[1][1] - m[2][2]);
        let inv = 0.5 / r;
        [0.5 * r, (m[1][0] + m[0][1]) * inv, (m[0][2] + m[2][0]) * inv, (m[2][1] - m[1][2]) * inv]
    } else if m[1][1] > m[2][2] {
        let r = root(1.0 + m[1][1] - m[0][0] - m[2][2]);
        let inv = 0.5 / r;
        [(m[1][0] + m[0][1]) * inv, 0.5 * r, (m[2][1] + m[1][2]) * inv, (m[0][2] - m[2][0]) * inv]
    } else {
        let r = root(1.0 + m[2][2] - m[0][0] - m[1][1]);
        let inv = 0.5 / r;
        [(m[0][2] + m[2][0]) * inv, (m[2][1] + m[1][2]) * inv, 0.5 * r, (m[1][0] - m[0][1]) * inv]
    };
    // a unit quaternion with a negative w is the canonical one
    let mut scale = q[0] * q[0] + q[1] * q[1] + q[2] * q[2] + q[3] * q[3];
    if scale != 0.0 {
        scale = ((if q[3] >= 0.0 { -32767.0 } else { 32767.0 }) / (scale as f64).sqrt()) as f32;
    }
    let o = [m[0][3], m[1][3], m[2][3]].map(|v| super::c_short(v * origininvscale));
    let q = q.map(|v| super::c_short(v * scale));
    [o[0], o[1], o[2], q[0], q[1], q[2], q[3]]
}

/// the quaternion with a w that is not positive, normalized: Vector4Negate and Vector4Normalize2
#[inline(always)]
pub fn canonical_quat(mut q: [f32; 4]) -> [f32; 4] {
    if q[3] > 0.0 {
        q = q.map(|v| -v);
    }
    let mut ilength = q[0] * q[0] + q[1] * q[1] + q[2] * q[2] + q[3] * q[3];
    if ilength != 0.0 {
        ilength = (1.0 / (ilength as f64).sqrt()) as f32;
    }
    q.map(|v| v * ilength)
}

/// VectorNormalize
pub fn normalize(v: &mut [f32]) {
    let mut ilength = v[0] * v[0] + v[1] * v[1] + v[2] * v[2];
    if ilength != 0.0 {
        ilength = (1.0 / (ilength as f64).sqrt()) as f32;
    }
    v.iter_mut().for_each(|x| *x *= ilength);
}
