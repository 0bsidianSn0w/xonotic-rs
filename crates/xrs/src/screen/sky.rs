// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), Dale Weiler and David Knapp (Cloudwalk)
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/r_sky.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Quake's sky sphere, and which sides of the sky box can be seen.

use crate::shadow::View;
use core::f64::consts::PI;
use core::ffi::c_int;

const GRID: usize = 32;
const VERTS: usize = (GRID + 1) * (GRID + 1);
const TRIS: usize = GRID * GRID * 2;

/// The sphere's points, texture coordinates and triangles (skyspherecalc).
///
/// # Safety
/// All writable and apart from each other.
#[no_mangle]
pub unsafe extern "C" fn xrs_sky_sphere(verts: *mut [[f32; 3]; VERTS], texcoords: *mut [[f32; 2]; VERTS], elements: *mut [[c_int; 3]; TRIS], elements16: *mut [[u16; 3]; TRIS]) {
    let step = 1.0 / GRID as f32;
    for (i, (v, t)) in (*verts).iter_mut().zip(&mut *texcoords).enumerate() {
        let a = (i / (GRID + 1)) as f32 * step;
        let b = (i % (GRID + 1)) as f32 * step;
        let (ax, ay) = ((a as f64 * PI * 2.0).cos() as f32, -(a as f64 * PI * 2.0).sin() as f32);
        let x = ((b as f64 + 0.5) * PI).cos() as f32;
        *v = [ax * x * 16.0, ay * x * 16.0, (-((b as f64 + 0.5) * PI).sin() * (16.0f32 / 3.0) as f64) as f32];
        let length = (3.0 / ((v[0] * v[0] + v[1] * v[1] + (v[2] * v[2] * 9.0)) as f64).sqrt()) as f32;
        *t = [v[0] * length, v[1] * length];
    }
    for (i, (e, e16)) in (*elements).iter_mut().zip(&mut *elements16).enumerate() {
        let corner = i / 2 / GRID * (GRID + 1) + i / 2 % GRID;
        let below = corner + GRID + 1;
        *e = if i % 2 == 0 { [corner, corner + 1, below] } else { [corner + 1, below + 1, below] }.map(|v| v as c_int);
        *e16 = e.map(|v| v as u16);
    }
}

/// The sky box's sides (bit 0 to 5: +x -x +y -y +z -z) that are at least partly on the screen. The C draws all of
/// them; the others have no pixels there. Works on the view's matrix, as the drawing does: the other vectors can be
/// old, and the frustum's planes stand still with r_lockvisibility.
///
/// # Safety
/// `view` valid.
#[no_mangle]
pub unsafe extern "C" fn xrs_sky_sides(view: *const View) -> c_int {
    /// for the rounding of the GPU's transforms, on a box 1 in radius
    const MARGIN: f32 = 0.001;
    let view = &*view;
    if view.useperspective == 0 {
        return 63;
    }
    let m = &view.matrix.m;
    let (fx, fy) = (view.frustum_x, view.frustum_y);
    // how far a corner is outside the 4 sides of the view, and behind it
    let outside = |c: [f32; 3]| {
        let along = |axis: usize| c[0] * m[0][axis] + c[1] * m[1][axis] + c[2] * m[2][axis];
        let (f, l, u) = (along(0), along(1), along(2));
        [l - f * fx, -l - f * fx, u - f * fy, -u - f * fy, -f]
    };
    let mut seen = 0;
    for side in 0..6 {
        let axis = side / 2;
        let mut nearest = [f32::MAX; 5];
        for (a, b) in [(-1.0, -1.0), (-1.0, 1.0), (1.0, -1.0), (1.0, 1.0)] {
            let mut c = [0.0; 3];
            c[axis] = if side % 2 == 0 { 1.0 } else { -1.0 };
            c[(axis + 1) % 3] = a;
            c[(axis + 2) % 3] = b;
            for (n, o) in nearest.iter_mut().zip(outside(c)) {
                *n = n.min(o);
            }
        }
        // (a NaN or infinity anywhere draws it)
        if !nearest.iter().any(|&n| n > MARGIN * (1.0 + fx.abs() + fy.abs()) && n < f32::MAX) {
            seen |= 1 << side;
        }
    }
    seen
}

#[cfg(test)]
mod tests {
    use super::*;

    /// every direction on the screen meets a side that is drawn, and usually some are not
    #[test]
    fn sides_cover_the_screen() {
        let mut seed = 7u64;
        let mut random = || {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 40) as f32 / (1 << 24) as f32
        };
        let mut skipped = 0;
        for _ in 0..20000 {
            // Safety: plain numbers
            let mut view: View = unsafe { core::mem::zeroed() };
            let angles = [random() * 360.0 - 180.0, random() * 360.0, random() * 360.0].map(|a| if random() < 0.2 { (a / 45.0).round() * 45.0 } else { a });
            view.matrix = crate::matrix::Matrix4x4::from_quake_entity([random() * 9000.0, 5.0, -70.0], angles, 1.0);
            view.useperspective = 1;
            (view.frustum_x, view.frustum_y) = (0.05 + random() * 2.5, 0.05 + random() * 2.0);
            let sides = unsafe { xrs_sky_sides(&view) };
            skipped += 6 - sides.count_ones();
            for i in 0..200 {
                let mut at = [random() * 2.0 - 1.0, random() * 2.0 - 1.0];
                if i < 100 {
                    at[i % 2] = at[i % 2].signum();
                }
                let d: [f32; 3] = core::array::from_fn(|r| view.matrix.m[r][0] + view.matrix.m[r][1] * at[0] * view.frustum_x + view.matrix.m[r][2] * at[1] * view.frustum_y);
                let axis = (0..3).max_by(|&a, &b| d[a].abs().total_cmp(&d[b].abs())).unwrap();
                assert!(sides >> (axis * 2 + (d[axis] < 0.0) as usize) & 1 == 1, "{sides:b} {d:?}");
            }
        }
        assert!(skipped > 20000 * 2, "{skipped}");
    }
}
