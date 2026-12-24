// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk) and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/gl_rmain.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! The part of the screen the sky is on.

use crate::matrix::Matrix4x4;
use crate::v4::V4;
use core::ffi::c_int;

/// The box around `count` vertices after `matrix` (in R_DrawTextureSurfaceList_Sky). Returns false if there are none.
///
/// # Safety
/// `vertex3f` has `count` vertices.
#[no_mangle]
pub unsafe extern "C" fn xrs_rmain_bounds(matrix: *const Matrix4x4, vertex3f: *const [f32; 3], count: c_int, mins: *mut [f32; 3], maxs: *mut [f32; 3]) -> bool {
    if count <= 0 {
        return false;
    }
    let m = &(*matrix).m;
    let column = |c: usize| V4::new([m[0][c], m[1][c], m[2][c], 0.0]);
    let (x, y, z, w) = (column(0), column(1), column(2), column(3));
    // Matrix4x4_Transform
    let transform = |v: &[f32; 3]| V4::splat(v[0]) * x + V4::splat(v[1]) * y + V4::splat(v[2]) * z + w;
    let vertices = core::slice::from_raw_parts(vertex3f, count as usize);
    let mut lo = transform(&vertices[0]);
    let mut hi = lo;
    for v in &vertices[1..] {
        let p = transform(v);
        // (a NaN changes nothing, as in the C)
        lo = p.min(lo);
        hi = p.max(hi);
    }
    *mins = lo.xyz();
    *maxs = hi.xyz();
    true
}
