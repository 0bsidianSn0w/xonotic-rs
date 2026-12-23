// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk) and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/clvm_cmds.c, engine/svvm_cmds.c (skel_build) and engine/matrixlib.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Blending animation poses into a skeleton object (replaces the bone loop of VM_CL_skel_build and VM_SV_skel_build,
//! which are the same). QuakeC reads the results back, so they are exact: every sum and product is rounded to float
//! or kept in double where the C's matrixlib functions do so. Rows are computed as four-float vectors.

use crate::sys::{frameblend_t, matrix4x4_t};

pub(crate) type Row = [f32; 4];

/// Matrix4x4_FromBonePose7s, its first three rows (the fourth is always 0 0 0 1). The quaternion's products are
/// done in double, as the arguments of Matrix4x4_FromOriginQuat are.
#[inline(always)]
pub(crate) fn from_pose7s(scale: f32, p: &[i16; 7]) -> [Row; 3] {
    let qs = if p[6] > 0 { -1.0f32 / 32767.0 } else { 1.0f32 / 32767.0 };
    let o = [p[0] as f32 * scale, p[1] as f32 * scale, p[2] as f32 * scale];
    let q = [(p[3] as f32 * qs) as f64, (p[4] as f32 * qs) as f64, (p[5] as f32 * qs) as f64, (p[6] as f32 * qs) as f64];
    let (xx, yy, zz) = (q[0] * q[0], q[1] * q[1], q[2] * q[2]);
    let (xy, xz, yz) = (q[0] * q[1], q[0] * q[2], q[1] * q[2]);
    let (xw, yw, zw) = (q[0] * q[3], q[1] * q[3], q[2] * q[3]);
    [
        [(1.0 - 2.0 * (yy + zz)) as f32, (2.0 * (xy - zw)) as f32, (2.0 * (xz + yw)) as f32, o[0]],
        [(2.0 * (xy + zw)) as f32, (1.0 - 2.0 * (xx + zz)) as f32, (2.0 * (yz - xw)) as f32, o[1]],
        [(2.0 * (xz - yw)) as f32, (2.0 * (yz + xw)) as f32, (1.0 - 2.0 * (xx + yy)) as f32, o[2]],
    ]
}

/// Matrix4x4_Normalize3: scales the three columns of the rotation to length 1 (the translation column by 1)
#[inline(always)]
pub(crate) fn normalize3(m: &mut [Row; 3]) {
    let mut scale = [1.0f64; 4];
    for (i, s) in scale.iter_mut().enumerate().take(3) {
        let l = ((m[0][i] * m[0][i] + m[1][i] * m[1][i] + m[2][i] * m[2][i]) as f64).sqrt();
        *s = if l != 0.0 { 1.0 / l } else { l };
    }
    for r in m {
        for i in 0..4 {
            r[i] = (r[i] as f64 * scale[i]) as f32;
        }
    }
}

/// The bone loop of skel_build: for each bone the weighted sum of its poses, normalized, blended with the bone's
/// current matrix (`retainfrac` of the current one).
///
/// `poses` holds `num_bones` poses per frame. Frames outside it (the C reads past it) are left out.
pub fn skel_build(bones: &mut [matrix4x4_t], firstbone: usize, poses: &[[i16; 7]], num_bones: usize, posescale: f32, blends: &[frameblend_t], retainfrac: f32) {
    let frac = retainfrac as f64;
    // the fourth row doesn't depend on the bone: 0 0 0 and the sum of the weights
    let mut last = [0.0f32; 4];
    for b in blends {
        for (l, v) in last.iter_mut().zip([0.0f64, 0.0, 0.0, 1.0]) {
            *l = (*l as f64 + v * b.lerp as f64) as f32;
        }
    }
    for (n, bone) in bones.iter_mut().enumerate() {
        let mut m = [[0.0f32; 4]; 3];
        for b in blends {
            let Some(pose) = usize::try_from(b.subframe).ok().and_then(|f| poses.get(f.checked_mul(num_bones)?.checked_add(firstbone + n)?)) else { continue };
            let w = b.lerp as f64;
            let add = from_pose7s(posescale, pose);
            for (r, a) in m.iter_mut().zip(&add) {
                for i in 0..4 {
                    r[i] = (r[i] as f64 + a[i] as f64 * w) as f32;
                }
            }
        }
        normalize3(&mut m);
        // Matrix4x4_Interpolate: the difference in float, the rest in double
        for (out, r) in bone.m.iter_mut().zip([m[0], m[1], m[2], last]) {
            for i in 0..4 {
                out[i] = (r[i] as f64 + frac * (out[i] - r[i]) as f64) as f32;
            }
        }
    }
}

/// [`skel_build`] for bones `firstbone` to `lastbone` (nothing if `lastbone` < `firstbone`).
///
/// # Safety
/// `relativetransforms` has more than `lastbone` matrices, `poses7s` `num_poses` * `num_bones` poses of 7 shorts,
/// `frameblend` `numblends` entries; 0 <= `firstbone`.
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn xrs_skel_build(relativetransforms: *mut matrix4x4_t, firstbone: i32, lastbone: i32, poses7s: *const i16, num_poses: i32, num_bones: i32, posescale: f32, frameblend: *const frameblend_t, numblends: i32, retainfrac: f32) {
    if firstbone < 0 || lastbone < firstbone {
        return;
    }
    let first = firstbone as usize;
    let bones = std::slice::from_raw_parts_mut(relativetransforms.add(first), lastbone as usize - first + 1);
    let poses: &[[i16; 7]] = if poses7s.is_null() { &[] } else { std::slice::from_raw_parts(poses7s as *const [i16; 7], num_poses.max(0) as usize * num_bones.max(0) as usize) };
    let blends: &[frameblend_t] = if numblends > 0 { std::slice::from_raw_parts(frameblend, numblends as usize) } else { &[] };
    skel_build(bones, first, poses, num_bones as usize, posescale, blends, retainfrac);
}
