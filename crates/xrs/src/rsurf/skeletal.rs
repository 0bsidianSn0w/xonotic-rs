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

//! Skeletal animation on the CPU, for batches whose vertices have to be changed after it (normally the vertex shader
//! does it).

use super::simd::V;

/// The arrays of a batch: vertex3f, then (null if not needed) normal3f, svector3f and tvector3f.
///
/// # Safety
/// `count` vertices in each array, `transforms` has 12 floats for each bone that `index4ub` names.
pub unsafe fn animate(transforms: *const f32, index4ub: *const u8, weight4ub: *const u8, count: usize, vertex3f: *mut f32, normal3f: *mut f32, svector3f: *mut f32, tvector3f: *mut f32) {
    match (!normal3f.is_null(), !svector3f.is_null() && !tvector3f.is_null()) {
        (false, _) => run::<false, false>(transforms, index4ub, weight4ub, count, vertex3f, [normal3f, svector3f, tvector3f]),
        (true, false) => run::<true, false>(transforms, index4ub, weight4ub, count, vertex3f, [normal3f, svector3f, tvector3f]),
        (true, true) => run::<true, true>(transforms, index4ub, weight4ub, count, vertex3f, [normal3f, svector3f, tvector3f]),
    }
}

/// the 3 rows of the blended matrix
#[inline(always)]
unsafe fn blend(transforms: *const f32, si: [u8; 4], sw: [u8; 4]) -> [V; 3] {
    let row = |bone: usize, r: usize| V::load(transforms.add(si[bone] as usize * 12 + r * 4));
    if sw[0] == 255 {
        // common case - only one matrix
        return [row(0, 0), row(0, 1), row(0, 2)];
    }
    let w = |k: usize| V::splat(sw[k] as f32 * (1.0 / 255.0));
    let (w0, w1) = (w(0), w(1));
    let two = |r: usize| row(0, r) * w0 + row(1, r) * w1;
    if sw[2] == 0 && sw[3] == 0 {
        return [two(0), two(1), two(2)];
    }
    let (w2, w3) = (w(2), w(3));
    let four = |r: usize| two(r) + row(2, r) * w2 + row(3, r) * w3;
    [four(0), four(1), four(2)]
}

#[inline(always)]
unsafe fn run<const NORMALS: bool, const VECTORS: bool>(transforms: *const f32, index4ub: *const u8, weight4ub: *const u8, count: usize, vertex3f: *mut f32, directions: [*mut f32; 3]) {
    let zero = V::splat(0.0);
    let mut matrix = [zero; 4];
    let mut normalmatrix = [zero; 3];
    let mut last = None;
    for i in 0..count {
        let si = (index4ub as *const [u8; 4]).add(i).read();
        let sw = (weight4ub as *const [u8; 4]).add(i).read();
        // neighbours often hang on the same bones
        if last != Some((si, sw)) {
            last = Some((si, sw));
            let rows = blend(transforms, si, sw);
            matrix = V::transpose3(rows[0], rows[1], rows[2]);
            if NORMALS {
                // the normal transformation matrix is a set of cross products...
                // is actually transpose(inverse(m)) * det(m)
                // (the C makes its rows from m's rows; its columns are the same products of m's columns)
                normalmatrix = [matrix[1].cross(matrix[2]), matrix[2].cross(matrix[0]), matrix[0].cross(matrix[1])];
            }
        }
        if !vertex3f.is_null() {
            let p = vertex3f.add(i * 3);
            let v = V::load3(p);
            (v.lane::<0>() * matrix[0] + v.lane::<1>() * matrix[1] + v.lane::<2>() * matrix[2] + matrix[3]).store3(p);
        }
        let direction = |p: *mut f32| {
            let p = p.add(i * 3);
            let v = V::load3(p);
            (v.lane::<0>() * normalmatrix[0] + v.lane::<1>() * normalmatrix[1] + v.lane::<2>() * normalmatrix[2]).normalize().store3(p);
        };
        if NORMALS {
            direction(directions[0]);
        }
        if VECTORS {
            direction(directions[1]);
            direction(directions[2]);
        }
    }
}
